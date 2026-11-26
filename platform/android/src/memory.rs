use jni::{objects::JClass, sys::jint};

/// `RmailActivity.onTrimMemory`, with the device's API level.
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_denisotree_rmail_RmailActivity_nativeTrimMemory(
    _env: jni::JNIEnv,
    _class: JClass,
    level: jint,
    sdk: jint,
) {
    rmail::platform::trim_memory(level, sdk);
}
