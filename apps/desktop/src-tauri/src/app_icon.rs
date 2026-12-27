//! 入っているアプリと、そのアイコン。各社のロゴを配布物に含めないため、OS から受け取る。

use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSWorkspace};
use objc2_foundation::{NSDictionary, NSPoint, NSRect, NSSize, NSString, NSURL};

/// 一覧では24ポイントで出す。高解像度の画面でもぼやけない大きさにする。
const PIXELS: f64 = 64.0;

fn location(bundle_id: &str) -> Option<Retained<NSURL>> {
    let id = NSString::from_str(bundle_id);
    NSWorkspace::sharedWorkspace().URLForApplicationWithBundleIdentifier(&id)
}

pub fn is_installed(bundle_id: &str) -> bool {
    location(bundle_id).is_some()
}

/// アプリが見つからなければ `None`
pub fn png(bundle_id: &str) -> Option<Vec<u8>> {
    let path = location(bundle_id)?.path()?;
    let icon = NSWorkspace::sharedWorkspace().iconForFile(&path);
    let mut frame = NSRect::new(NSPoint::ZERO, NSSize::new(PIXELS, PIXELS));
    // SAFETY: `frame` は呼び出しの間だけ使われ、ヒントは渡さない。
    let image = unsafe { icon.CGImageForProposedRect_context_hints(&mut frame, None, None) }?;
    let bitmap = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &image);
    // SAFETY: 属性は渡さない。
    let data = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }?;
    Some(data.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_apps_have_a_small_png_icon() {
        // どの Mac にも入っているアプリで確かめる。
        let icon = png("com.apple.finder").unwrap();
        assert!(icon.starts_with(b"\x89PNG"));
        let width = u32::from_be_bytes(icon[16..20].try_into().unwrap());
        assert!((64..=256).contains(&width), "{width}");
        assert_eq!(png("com.example.missing"), None);
        assert!(is_installed("com.apple.finder"));
        assert!(!is_installed("com.example.missing"));
    }
}
