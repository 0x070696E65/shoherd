use capataz_adapters::{HarnessHomes, detect_log_sources};
use capataz_core::LogSource;

// ログが多いと数えるのに時間がかかるため、画面を止めないよう別スレッドで動かす。
#[tauri::command(async)]
fn log_sources() -> Result<Vec<LogSource>, String> {
    let homes = HarnessHomes::from_env().map_err(|error| error.to_string())?;
    Ok(detect_log_sources(&homes))
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![log_sources])
        .run(tauri::generate_context!())
        .expect("Capataz を起動できませんでした");
}
