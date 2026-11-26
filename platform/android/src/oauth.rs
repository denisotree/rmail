use async_trait::async_trait;
use rmail::rmail_core::{
    error::{CoreError, Result},
    models::Provider,
    oauth::redirect::{OAuthRedirectBroker, OAuthRedirectSession, PlatformAuthorization},
};
use jni::{
    JNIEnv, JavaVM,
    objects::{GlobalRef, JClass, JObject, JString, JValue},
    sys::{JNI_FALSE, JNI_TRUE, jlong},
};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicI64, Ordering},
    },
    time::Duration,
};
use tokio::sync::oneshot;

struct BrokerState {
    pending_google: Mutex<HashMap<i64, oneshot::Sender<Result<PlatformAuthorization>>>>,
    /// The visible activity, which interactive sign-in needs. `None` once it
    /// has ended, or in a process started without it.
    activity: Mutex<Option<GlobalRef>>,
    /// The Application, for authorization without the activity.
    context: GlobalRef,
    vm: JavaVM,
    next_request: AtomicI64,
}

pub(super) struct AndroidOAuthBroker {
    state: Arc<BrokerState>,
}

static BROKER: OnceLock<Arc<AndroidOAuthBroker>> = OnceLock::new();

impl AndroidOAuthBroker {
    pub(super) fn global(app: &slint::android::AndroidApp) -> Result<Arc<Self>> {
        // SAFETY: Android owns this process-wide VM pointer for the lifetime of
        // the process. JavaVM is a non-owning handle.
        let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) }
            .map_err(|error| CoreError::Other(format!("Android Java VM: {error}")))?;
        let mut env = vm
            .attach_current_thread()
            .map_err(|error| CoreError::Other(format!("attach Android UI thread: {error}")))?;
        // SAFETY: Android keeps the Activity reference valid during this call;
        // new_global_ref promotes it before the borrowed JObject is dropped.
        let activity = unsafe { JObject::from_raw(app.activity_as_ptr().cast()) };
        let retained = env
            .new_global_ref(&activity)
            .map_err(|error| CoreError::Other(format!("retain Android Activity: {error}")))?;

        if let Some(broker) = BROKER.get() {
            *broker
                .state
                .activity
                .lock()
                .map_err(|_| CoreError::Other("OAuth Activity lock is unavailable".into()))? =
                Some(retained);
            return Ok(broker.clone());
        }
        let context = application_context(&mut env, &activity)?;
        drop(env);
        Self::install(vm, context, Some(retained))
    }

    /// The broker for a process that runs without the activity, such as a
    /// check for new mail in the background: it refreshes tokens, and leaves
    /// signing in to the app. `context` is any Context of the app.
    pub(super) fn background(vm: JavaVM, context: &JObject) -> Result<Arc<Self>> {
        if let Some(broker) = BROKER.get() {
            return Ok(broker.clone());
        }
        let mut env = vm
            .attach_current_thread()
            .map_err(|error| CoreError::Other(format!("attach Android thread: {error}")))?;
        let context = application_context(&mut env, context)?;
        drop(env);
        Self::install(vm, context, None)
    }

    fn install(vm: JavaVM, context: GlobalRef, activity: Option<GlobalRef>) -> Result<Arc<Self>> {
        let broker = Arc::new(Self {
            state: Arc::new(BrokerState {
                pending_google: Mutex::new(HashMap::new()),
                activity: Mutex::new(activity),
                context,
                vm,
                next_request: AtomicI64::new(1),
            }),
        });
        let _ = BROKER.set(broker.clone());
        BROKER
            .get()
            .cloned()
            .ok_or_else(|| CoreError::Other("Android OAuth broker initialization failed".into()))
    }

    /// The activity ended: authorization goes through the Application until
    /// another one starts.
    pub(super) fn activity_ended() {
        if let Some(broker) = BROKER.get()
            && let Ok(mut activity) = broker.state.activity.lock()
        {
            *activity = None;
        }
    }

    async fn authorize_google(
        &self,
        scopes: &[&str],
        interactive: bool,
    ) -> Result<PlatformAuthorization> {
        let request_id = self.state.next_request.fetch_add(1, Ordering::Relaxed);
        let (sender, receiver) = oneshot::channel();
        self.state
            .pending_google
            .lock()
            .map_err(|_| CoreError::Other("Google authorization lock is unavailable".into()))?
            .insert(request_id, sender);

        let launch = (|| -> std::result::Result<(), jni::errors::Error> {
            let mut env = self.state.vm.attach_current_thread()?;
            let activity = self
                .state
                .activity
                .lock()
                .map_err(|_| jni::errors::Error::NullPtr("Android Activity lock"))?;
            let scope_array =
                env.new_object_array(scopes.len() as i32, "java/lang/String", JObject::null())?;
            for (index, scope) in scopes.iter().enumerate() {
                let value = env.new_string(scope)?;
                env.set_object_array_element(&scope_array, index as i32, value)?;
            }
            match activity.as_ref() {
                Some(activity) => {
                    env.call_method(
                        activity.as_obj(),
                        "authorizeGoogle",
                        "([Ljava/lang/String;JZ)V",
                        &[
                            JValue::Object(scope_array.as_ref()),
                            JValue::Long(request_id),
                            JValue::Bool(if interactive { JNI_TRUE } else { JNI_FALSE }),
                        ],
                    )?;
                }
                // Without the activity nobody can be asked: only a token
                // that needs no consent comes back.
                None => {
                    let class = crate::java::app_class(
                        &mut env,
                        self.state.context.as_obj(),
                        "io.github.denisotree.rmail.GoogleAuthorization",
                    )?;
                    env.call_static_method(
                        &class,
                        "authorize",
                        "(Landroid/content/Context;[Ljava/lang/String;J)V",
                        &[
                            JValue::Object(self.state.context.as_obj()),
                            JValue::Object(scope_array.as_ref()),
                            JValue::Long(request_id),
                        ],
                    )?;
                }
            }
            Ok(())
        })();

        if let Err(error) = launch {
            self.state
                .pending_google
                .lock()
                .ok()
                .and_then(|mut pending| pending.remove(&request_id));
            return Err(CoreError::Other(format!(
                "could not start Google authorization: {error}"
            )));
        }

        match tokio::time::timeout(Duration::from_secs(300), receiver).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(CoreError::Auth("Google authorization was cancelled".into())),
            Err(_) => {
                self.state
                    .pending_google
                    .lock()
                    .ok()
                    .and_then(|mut pending| pending.remove(&request_id));
                Err(CoreError::Auth("Google authorization timed out".into()))
            }
        }
    }
}

#[async_trait]
impl OAuthRedirectBroker for AndroidOAuthBroker {
    async fn begin(
        &self,
        _provider: Provider,
        _expected_state: &str,
    ) -> Result<Box<dyn OAuthRedirectSession>> {
        // Gmail signs in through the platform's authorization service.
        Err(CoreError::Auth(
            "this Android provider requires native authorization".into(),
        ))
    }

    async fn authorize_platform(
        &self,
        provider: Provider,
        scopes: &[&str],
        interactive: bool,
    ) -> Option<Result<PlatformAuthorization>> {
        if provider == Provider::Gmail {
            Some(self.authorize_google(scopes, interactive).await)
        } else {
            None
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_denisotree_rmail_RmailActivity_nativeGoogleAuthorizationResult(
    env: JNIEnv,
    _class: JClass,
    request_id: jlong,
    access_token: JString,
    expires_in: jlong,
    error: JString,
) {
    deliver_google_result(env, request_id, access_token, expires_in, error);
}

/// The answer to a request sent without the activity.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_denisotree_rmail_GoogleAuthorization_nativeResult(
    env: JNIEnv,
    _class: JClass,
    request_id: jlong,
    access_token: JString,
    expires_in: jlong,
    error: JString,
) {
    deliver_google_result(env, request_id, access_token, expires_in, error);
}

fn deliver_google_result(
    mut env: JNIEnv,
    request_id: jlong,
    access_token: JString,
    expires_in: jlong,
    error: JString,
) {
    let Some(broker) = BROKER.get() else {
        return;
    };
    let error = (!error.is_null())
        .then(|| env.get_string(&error).ok().map(String::from))
        .flatten()
        .unwrap_or_default();
    let result = if !error.is_empty() {
        if error.starts_with("needs_reauth:") {
            Err(CoreError::NeedsReauth)
        } else {
            Err(CoreError::Auth(format!(
                "Google authorization failed: {error}"
            )))
        }
    } else {
        let token = env
            .get_string(&access_token)
            .ok()
            .map(String::from)
            .filter(|value| !value.is_empty());
        match token {
            Some(access_token) => Ok(PlatformAuthorization {
                access_token,
                expires_in: (expires_in > 0).then_some(expires_in),
            }),
            None => Err(CoreError::Auth(
                "Google authorization returned no access token".into(),
            )),
        }
    };
    if let Ok(mut pending) = broker.state.pending_google.lock()
        && let Some(sender) = pending.remove(&request_id)
    {
        let _ = sender.send(result);
    }
}

/// The Application behind `context`, kept for the process.
fn application_context(env: &mut JNIEnv, context: &JObject) -> Result<GlobalRef> {
    let application = env
        .call_method(
            context,
            "getApplicationContext",
            "()Landroid/content/Context;",
            &[],
        )
        .and_then(|value| value.l())
        .map_err(|error| CoreError::Other(format!("Android application context: {error}")))?;
    env.new_global_ref(application)
        .map_err(|error| CoreError::Other(format!("retain Android application: {error}")))
}
