//! 接続ごとの通信量。

use std::collections::HashMap;
use std::sync::Arc;

use shoherd_core::{Flow, Kin, Millis};

/// ある1秒に増えた通信。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Moment {
    pub at: Millis,
    pub flows: Vec<Flow>,
    /// 通信したプロセスから、親をたどったもの。すぐに終わったプロセスは、自分だけになる
    pub kin: HashMap<u32, Arc<[Kin]>>,
    /// 測り直した最初か。前の接続の続きは分からない
    pub is_first: bool,
}

/// 通信量の測り方。テストでは固定の値に差し替える。
pub trait TrafficSource: Send + Sync {
    /// 測り始める。すでに測っていれば続ける。測れない環境では `false`
    fn start(&self) -> bool;
    fn stop(&self);
    /// 前に取り出した後の通信を、古い順に取り出す。
    fn take(&self) -> Vec<Moment>;
}

#[cfg(target_os = "macos")]
pub use crate::nettop::SystemTraffic;

/// 測る方法がない。
#[cfg(not(target_os = "macos"))]
#[derive(Default)]
pub struct SystemTraffic;

#[cfg(not(target_os = "macos"))]
impl TrafficSource for SystemTraffic {
    fn start(&self) -> bool {
        false
    }

    fn stop(&self) {}

    fn take(&self) -> Vec<Moment> {
        Vec::new()
    }
}
