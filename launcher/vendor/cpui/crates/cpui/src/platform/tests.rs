//! Clipboard newline conversion and shortcut keys.

use super::*;

#[test]
fn pasted_text_uses_unix_newlines() {
    assert_eq!(unix_newlines("a\r\nb\rc\nd".to_owned()), "a\nb\nc\nd");
    assert_eq!(unix_newlines("plain".to_owned()), "plain");
}

#[test]
fn copied_text_uses_windows_newlines_without_doubling() {
    assert_eq!(windows_newlines("a\nb"), "a\r\nb");
    assert_eq!(windows_newlines("a\r\nb\rc"), "a\r\nb\r\nc");
}

#[test]
fn shortcuts_on_non_latin_layouts_name_the_latin_key() {
    let at = |code| PhysicalKey::Code(code);
    // Russian: the C key types с, the V key м, the 2 key 2.
    assert_eq!(shortcut_char('с', at(KeyCode::KeyC), true), 'c');
    assert_eq!(shortcut_char('м', at(KeyCode::KeyV), true), 'v');
    // Greek, and a French digit key that types é.
    assert_eq!(shortcut_char('ψ', at(KeyCode::KeyC), true), 'c');
    assert_eq!(shortcut_char('é', at(KeyCode::Digit2), true), '2');
    // Typed alone, a key keeps its own character.
    assert_eq!(shortcut_char('с', at(KeyCode::KeyC), false), 'с');
    // A Latin layout keeps its letters wherever they are, as on Dvorak or AZERTY.
    assert_eq!(shortcut_char('j', at(KeyCode::KeyC), true), 'j');
    assert_eq!(shortcut_char('q', at(KeyCode::KeyA), true), 'q');
    // A key with no Latin letter or digit keeps its character.
    assert_eq!(shortcut_char('х', at(KeyCode::BracketLeft), true), 'х');
}

#[cfg(windows)]
#[test]
fn a_wheel_message_with_control_reads_as_control_held() {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{MSG, WM_MOUSEWHEEL};
    // What a precision touchpad sends for a pinch: a notch in the high word, Control in the low.
    let wheel = |w_param: usize| {
        let msg = MSG {
            hwnd: std::ptr::null_mut(),
            message: WM_MOUSEWHEEL,
            wParam: w_param,
            lParam: 0,
            time: 0,
            pt: POINT { x: 0, y: 0 },
        };
        super::windows::watch_wheel(std::ptr::from_ref(&msg).cast());
        super::wheel_control()
    };
    assert!(wheel((120 << 16) | 0x0008));
    assert!(!wheel(120 << 16));
}
