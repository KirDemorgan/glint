use std::time::{Duration, Instant};

use glint_shell::{HostWindow, HotkeyHook, ShellEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
    VIRTUAL_KEY, VK_CONTROL, VK_F24, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage,
};

fn key(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    KEYBD_EVENT_FLAGS(0)
                },
                ..KEYBDINPUT::default()
            },
        },
    }
}

fn pump_until(deadline: Duration) -> Vec<ShellEvent> {
    let started = Instant::now();
    let mut events = Vec::new();
    while started.elapsed() < deadline {
        let mut message = MSG::default();
        // SAFETY: a plain message pump on the thread that owns the host window.
        unsafe {
            while PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&raw const message);
                DispatchMessageW(&raw const message);
            }
        }
        events.extend(HostWindow::drain_events());
        if !events.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    events
}

#[test]
#[ignore = "injects keystrokes into the desktop session"]
fn pressing_the_hotkey_reaches_the_host_window_once() {
    let window = HostWindow::create().unwrap();
    let hook = HotkeyHook::install(
        vec![
            glint_shell::Hotkey::PRINT_SCREEN,
            "Ctrl+Alt+Shift+F24".parse().unwrap(),
        ],
        &window,
    )
    .unwrap();

    let chord = [VK_CONTROL, VK_MENU, VK_SHIFT, VK_F24];
    let mut inputs: Vec<INPUT> = chord.iter().map(|&vk| key(vk, false)).collect();
    inputs.push(key(VK_F24, false));
    inputs.extend(chord.iter().rev().map(|&vk| key(vk, true)));
    // SAFETY: fully initialised keyboard events.
    let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
    assert_eq!(sent as usize, inputs.len());

    assert_eq!(pump_until(Duration::from_secs(2)), [ShellEvent::Hotkey(1)]);
    assert!(
        pump_until(Duration::from_millis(200)).is_empty(),
        "auto-repeat must not fire again"
    );
    drop(hook);
}

#[test]
fn hook_installs_and_uninstalls_cleanly() {
    let window = HostWindow::create().unwrap();
    for _ in 0..3 {
        drop(HotkeyHook::install(vec![glint_shell::Hotkey::PRINT_SCREEN], &window).unwrap());
    }
}
