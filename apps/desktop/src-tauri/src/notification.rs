//! macOS の通知。
//!
//! 通知のプラグインが使う古い API では許可を求められず、通知は届いても画面に出ない。

use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use block2::RcBlock;
use objc2::runtime::Bool;
use objc2_foundation::{NSBundle, NSError, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotificationRequest,
    UNUserNotificationCenter,
};

/// `.app` から起動していないときに通知センターを使うと、アプリごと落ちる。
pub fn is_available() -> bool {
    let path = NSBundle::mainBundle().bundlePath().to_string();
    path.ends_with(".app")
}

/// 初めての起動では、OS が利用者に許可を尋ねる。2回目からは何も出ない。
pub fn request_permission() {
    // 許可の状態は通知を出すときに OS が判断するので、結果は使わない。
    let done = RcBlock::new(|_: Bool, _: *mut NSError| {});
    UNUserNotificationCenter::currentNotificationCenter()
        .requestAuthorizationWithOptions_completionHandler(UNAuthorizationOptions::Alert, &done);
}

pub fn show(title: &str, body: &str) {
    // 同じ ID の通知は前のものを置き換える。
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let number = COUNT.fetch_add(1, Ordering::Relaxed);
    let id = NSString::from_str(&format!("{}-{number}", process::id()));
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(title));
    content.setBody(&NSString::from_str(body));
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&id, &content, None);
    UNUserNotificationCenter::currentNotificationCenter()
        .addNotificationRequest_withCompletionHandler(&request, None);
}
