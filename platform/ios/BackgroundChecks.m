#import <BackgroundTasks/BackgroundTasks.h>
#import <UIKit/UIKit.h>
#include <os/lock.h>
#include <stdbool.h>

// Checking for new mail while rmail is in the background. Without a
// push server, iOS wakes the app now and then with a background app refresh
// task, at times it picks from how the app is used, and gives it about half a
// minute. src/platform/ios.rs owns the Rust side.

// Info.plist permits this identifier (BGTaskSchedulerPermittedIdentifiers).
static NSString *const RmailCheckIdentifier = @"io.github.denisotree.rmail.check";

// The earliest a check may start after the user left the app or the last
// check ended. iOS decides when it really runs.
static const NSTimeInterval RmailCheckInterval = 15 * 60;

void *rmail_stay_awake_begin(void);
void rmail_stay_awake_end(void *awake);

extern void *rmail_check_for_mail(void *context);
extern void rmail_cancel_check(void *check);
extern void rmail_release_check(void *check);
extern bool rmail_wants_background_checks(void);
extern void rmail_app_became_active(void);
extern void rmail_background_refresh_changed(void);

// Asks iOS for the next check, or cancels it when the user wants nothing a
// check brings. It may block, so it runs off the main thread.
static void rmail_schedule_check(void) {
    BGTaskScheduler *scheduler = BGTaskScheduler.sharedScheduler;
    if (!rmail_wants_background_checks()) {
        [scheduler cancelTaskRequestWithIdentifier:RmailCheckIdentifier];
        return;
    }
    BGAppRefreshTaskRequest *request =
        [[BGAppRefreshTaskRequest alloc] initWithIdentifier:RmailCheckIdentifier];
    request.earliestBeginDate = [NSDate dateWithTimeIntervalSinceNow:RmailCheckInterval];
    NSError *error = nil;
    // Fails while Background App Refresh is off, which Settings explains.
    if (![scheduler submitTaskRequest:request error:&error]) {
        NSLog(@"could not schedule a check for new mail: %@", error);
    }
}

// Keeps the app running in the background, up to the half minute or so iOS
// allows, until it is ended or iOS wants the time back.
@interface RmailAwake : NSObject
- (void)end;
@end

@implementation RmailAwake {
    os_unfair_lock _lock;
    UIBackgroundTaskIdentifier _task;
}

- (instancetype)init {
    if ((self = [super init])) {
        _lock = OS_UNFAIR_LOCK_INIT;
        __weak RmailAwake *weakSelf = self;
        // UIKit allows this from any thread.
        _task = [UIApplication.sharedApplication
            beginBackgroundTaskWithName:@"rmail"
                      expirationHandler:^{
                          [weakSelf end];
                      }];
    }
    return self;
}

- (void)end {
    os_unfair_lock_lock(&_lock);
    UIBackgroundTaskIdentifier task = _task;
    _task = UIBackgroundTaskInvalid;
    os_unfair_lock_unlock(&_lock);
    if (task != UIBackgroundTaskInvalid) {
        [UIApplication.sharedApplication endBackgroundTask:task];
    }
}

- (void)dealloc {
    [self end];
}
@end

void *rmail_stay_awake_begin(void) {
    return (__bridge_retained void *)[[RmailAwake alloc] init];
}

void rmail_stay_awake_end(void *awake) {
    RmailAwake *held = (__bridge_transfer RmailAwake *)awake;
    [held end];
}

// One check iOS started. It is completed once: when the app has told of the
// new mail, or when iOS wants its time back, whichever comes first.
@interface RmailCheck : NSObject
- (instancetype)initWithTask:(BGTask *)task;
- (void)start;
- (void)finish:(BOOL)success;
- (void)expire;
@end

@implementation RmailCheck {
    BGTask *_task;
    os_unfair_lock _lock;
    // The Rust side's handle, released with this object.
    void *_check;
    BOOL _finished;
}

- (instancetype)initWithTask:(BGTask *)task {
    if ((self = [super init])) {
        _task = task;
        _lock = OS_UNFAIR_LOCK_INIT;
    }
    return self;
}

- (void)start {
    // The Rust side keeps a reference until it reports back through
    // rmail_check_finished.
    void *check = rmail_check_for_mail((__bridge_retained void *)self);
    os_unfair_lock_lock(&_lock);
    _check = check;
    os_unfair_lock_unlock(&_lock);
}

- (void)finish:(BOOL)success {
    os_unfair_lock_lock(&_lock);
    BOOL first = !_finished;
    _finished = YES;
    os_unfair_lock_unlock(&_lock);
    if (first) {
        // The next check, now that this one has settled what the app wants.
        rmail_schedule_check();
        [_task setTaskCompletedWithSuccess:success];
    }
}

- (void)expire {
    os_unfair_lock_lock(&_lock);
    void *check = _check;
    os_unfair_lock_unlock(&_lock);
    if (check) {
        rmail_cancel_check(check);
    }
    [self finish:NO];
}

- (void)dealloc {
    if (_check) {
        rmail_release_check(_check);
    }
}
@end

// The Rust side is done with a check; `context` is the reference it kept.
void rmail_check_finished(void *context, bool checked) {
    RmailCheck *check = (__bridge_transfer RmailCheck *)context;
    [check finish:checked];
}

// Called on the main thread before the app finishes launching, as iOS
// requires of a background task's launch handler.
void rmail_register_background_checks(void) {
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        [BGTaskScheduler.sharedScheduler
            registerForTaskWithIdentifier:RmailCheckIdentifier
                               usingQueue:nil
                            launchHandler:^(BGTask *task) {
                                RmailCheck *check = [[RmailCheck alloc] initWithTask:task];
                                task.expirationHandler = ^{
                                    [check expire];
                                };
                                [check start];
                            }];
        NSNotificationCenter *center = NSNotificationCenter.defaultCenter;
        NSOperationQueue *main = NSOperationQueue.mainQueue;
        [center addObserverForName:UIApplicationDidEnterBackgroundNotification
                            object:nil
                             queue:main
                        usingBlock:^(NSNotification *notification) {
                            (void)notification;
                            void *awake = rmail_stay_awake_begin();
                            dispatch_async(dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{
                                rmail_schedule_check();
                                rmail_stay_awake_end(awake);
                            });
                        }];
        [center addObserverForName:UIApplicationDidBecomeActiveNotification
                            object:nil
                             queue:main
                        usingBlock:^(NSNotification *notification) {
                            (void)notification;
                            rmail_app_became_active();
                        }];
        for (NSNotificationName name in @[
                 UIApplicationBackgroundRefreshStatusDidChangeNotification,
                 NSProcessInfoPowerStateDidChangeNotification,
             ]) {
            [center addObserverForName:name
                                object:nil
                                 queue:main
                            usingBlock:^(NSNotification *notification) {
                                (void)notification;
                                rmail_background_refresh_changed();
                            }];
        }
    });
}

// Whether the app is in front of the user. Main thread only.
bool rmail_app_is_active(void) {
    return UIApplication.sharedApplication.applicationState == UIApplicationStateActive;
}

// 0 when iOS checks for mail in the background, 1 when Background App Refresh
// is off for the app or restricted, 2 in Low Power Mode, which turns it off
// for every app. Main thread only.
int rmail_background_refresh_state(void) {
    if (NSProcessInfo.processInfo.isLowPowerModeEnabled) {
        return 2;
    }
    return UIApplication.sharedApplication.backgroundRefreshStatus ==
                   UIBackgroundRefreshStatusAvailable
               ? 0
               : 1;
}

static void rmail_open(NSString *link) {
    dispatch_async(dispatch_get_main_queue(), ^{
        NSURL *url = [NSURL URLWithString:link];
        if (url) {
            [UIApplication.sharedApplication openURL:url options:@{} completionHandler:nil];
        }
    });
}

// The app's notification settings.
void rmail_open_notification_settings(void) {
    rmail_open(UIApplicationOpenNotificationSettingsURLString);
}

// The app's page in Settings, where Background App Refresh is turned on.
void rmail_open_app_settings(void) {
    rmail_open(UIApplicationOpenSettingsURLString);
}
