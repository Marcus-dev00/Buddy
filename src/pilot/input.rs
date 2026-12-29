//! Safe `SendInput` takeover wrapper with hard E-Stop:
//! pressing `Esc` or moving the mouse >24 px immediately aborts the takeover.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT,
    KEYEVENTF_KEYUP, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEINPUT, VIRTUAL_KEY,
    VK_CONTROL, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, SetCursorPos};

use crate::memory::media::{write_text_to_clipboard, SelfCopyGuard};

const VK_V: VIRTUAL_KEY = VIRTUAL_KEY(0x56);

pub struct EStopGuard {
    cancel: Arc<AtomicBool>,
    last_x: i32,
    last_y: i32,
}

impl EStopGuard {
    pub fn new(cancel: Arc<AtomicBool>) -> Self {
        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }
        Self {
            cancel,
            last_x: pt.x,
            last_y: pt.y,
        }
    }

    pub fn check(&self) -> Result<(), String> {
        if self.cancel.load(Ordering::Acquire) {
            return Err("Stopped by user".into());
        }
        unsafe {
            if (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0 {
                self.cancel.store(true, Ordering::Release);
                return Err("E-Stop (Esc)".into());
            }
            let mut pt = POINT::default();
            if GetCursorPos(&mut pt).is_ok() {
                let dx = (pt.x - self.last_x).abs();
                let dy = (pt.y - self.last_y).abs();
                if dx > 24 || dy > 24 {
                    self.cancel.store(true, Ordering::Release);
                    return Err("E-Stop (mouse moved)".into());
                }
            }
        }
        Ok(())
    }

    pub fn sleep_checked(&self, ms: u64) -> Result<(), String> {
        let mut elapsed = 0u64;
        while elapsed < ms {
            self.check()?;
            let step = (ms - elapsed).min(20);
            std::thread::sleep(Duration::from_millis(step));
            elapsed += step;
        }
        self.check()
    }

    pub fn click_at(&mut self, x: i32, y: i32) -> Result<(), String> {
        self.check()?;
        unsafe {
            let _ = SetCursorPos(x, y);
            self.last_x = x;
            self.last_y = y;
            self.sleep_checked(60)?;
            let inputs = [
                INPUT {
                    r#type: INPUT_MOUSE,
                    Anonymous: INPUT_0 {
                        mi: MOUSEINPUT {
                            dwFlags: MOUSEEVENTF_LEFTDOWN,
                            ..Default::default()
                        },
                    },
                },
                INPUT {
                    r#type: INPUT_MOUSE,
                    Anonymous: INPUT_0 {
                        mi: MOUSEINPUT {
                            dwFlags: MOUSEEVENTF_LEFTUP,
                            ..Default::default()
                        },
                    },
                },
            ];
            let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
        }
        Ok(())
    }

    pub fn press_key(&self, vk: VIRTUAL_KEY) -> Result<(), String> {
        self.check()?;
        let inputs = [
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: vk,
                        ..Default::default()
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: vk,
                        dwFlags: KEYEVENTF_KEYUP,
                        ..Default::default()
                    },
                },
            },
        ];
        unsafe {
            let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
        }
        Ok(())
    }

    pub fn paste_text(&self, text: &str, clip_guard: &SelfCopyGuard) -> Result<(), String> {
        self.check()?;
        write_text_to_clipboard(text, clip_guard)?;
        self.sleep_checked(80)?;
        let inputs = [
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_CONTROL,
                        ..Default::default()
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_V,
                        ..Default::default()
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_V,
                        dwFlags: KEYEVENTF_KEYUP,
                        ..Default::default()
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_CONTROL,
                        dwFlags: KEYEVENTF_KEYUP,
                        ..Default::default()
                    },
                },
            },
        ];
        unsafe {
            let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
        }
        Ok(())
    }
}
