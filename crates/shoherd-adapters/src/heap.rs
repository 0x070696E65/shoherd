//! 使い終わったメモリを OS に返す。

/// 解放した後もアロケータが持ち続ける分を返す。
///
/// ログを読むと数十 MB を使う。次に呼ばれるまで待つだけの `shoherd mcp` が、それを抱えたままにならないようにする。
pub fn give_back_memory() {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn malloc_zone_pressure_relief(zone: *mut libc::c_void, goal: usize) -> usize;
        }
        // SAFETY: NULL はすべてのゾーン、0 はできるだけ多くを表す。使っている分には触れない。
        unsafe { malloc_zone_pressure_relief(std::ptr::null_mut(), 0) };
    }
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: 引数は、残しておく大きさ。使っている分には触れない。
    unsafe {
        libc::malloc_trim(0);
    }
}
