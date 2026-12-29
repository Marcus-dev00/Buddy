//! Windows UI Automation (UIA) inspector for target apps plus high-risk prompt detection.

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationInvokePattern, TreeScope_Subtree,
    UIA_ButtonControlTypeId, UIA_DocumentControlTypeId, UIA_EditControlTypeId,
    UIA_InvokePatternId,
};

#[derive(Clone, Debug)]
pub struct UiElementInfo {
    #[allow(dead_code)]
    pub name: String,
    pub control_type: i32,
    pub cx: i32,
    pub cy: i32,
    pub area: i64,
}

const MAX_SCAN_ELEMENTS: i32 = 140;

pub fn scan_interactive_elements(hwnd: HWND) -> Vec<UiElementInfo> {
    let mut out = Vec::new();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(auto): windows_core::Result<IUIAutomation> =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
        else {
            return out;
        };
        let Ok(root) = auto.ElementFromHandle(hwnd) else {
            return out;
        };
        let Ok(cond) = auto.CreateTrueCondition() else {
            return out;
        };
        let Ok(arr) = root.FindAll(TreeScope_Subtree, &cond) else {
            return out;
        };
        let len = arr.Length().unwrap_or(0).min(MAX_SCAN_ELEMENTS);
        for i in 0..len {
            let Ok(el) = arr.GetElement(i) else {
                continue;
            };
            let Ok(ctype) = el.CurrentControlType() else {
                continue;
            };
            if ctype != UIA_ButtonControlTypeId
                && ctype != UIA_EditControlTypeId
                && ctype != UIA_DocumentControlTypeId
            {
                continue;
            }
            let Ok(rc) = el.CurrentBoundingRectangle() else {
                continue;
            };
            let w = (rc.right - rc.left) as i64;
            let h = (rc.bottom - rc.top) as i64;
            if w <= 4 || h <= 4 {
                continue;
            }
            let name = el
                .CurrentName()
                .map(|b| b.to_string())
                .unwrap_or_default();
            out.push(UiElementInfo {
                name,
                control_type: ctype.0,
                cx: rc.left + (w / 2) as i32,
                cy: rc.top + (h / 2) as i32,
                area: w * h,
            });
        }
    }
    out
}

/// Attempts to invoke a button whose UIA name contains any keyword (returns fallback click coords if unsupported).
pub fn try_invoke_button(hwnd: HWND, keywords: &[&str]) -> Option<(i32, i32)> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let auto: IUIAutomation =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
        let root = auto.ElementFromHandle(hwnd).ok()?;
        let cond = auto.CreateTrueCondition().ok()?;
        let arr = root.FindAll(TreeScope_Subtree, &cond).ok()?;
        let len = arr.Length().unwrap_or(0).min(MAX_SCAN_ELEMENTS);
        for i in 0..len {
            let Ok(el) = arr.GetElement(i) else {
                continue;
            };
            if el.CurrentControlType().ok() != Some(UIA_ButtonControlTypeId) {
                continue;
            }
            let name = el
                .CurrentName()
                .map(|b| b.to_string().to_lowercase())
                .unwrap_or_default();
            if name.is_empty() || !keywords.iter().any(|k| name.contains(&k.to_lowercase())) {
                continue;
            }
            if let Ok(inv) = el.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
                if inv.Invoke().is_ok() {
                    return Some((-1, -1)); // Invoked cleanly via UIA without moving mouse
                }
            }
            if let Ok(rc) = el.CurrentBoundingRectangle() {
                if rc.right > rc.left && rc.bottom > rc.top {
                    return Some(((rc.left + rc.right) / 2, (rc.top + rc.bottom) / 2));
                }
            }
        }
    }
    None
}

/// Picks the most likely chat composer / input box (lowest visible Edit/Document with decent size).
pub fn find_primary_input_point(hwnd: HWND) -> Option<(i32, i32)> {
    let elems = scan_interactive_elements(hwnd);
    let mut best: Option<&UiElementInfo> = None;
    for el in &elems {
        if el.control_type != UIA_EditControlTypeId.0
            && el.control_type != UIA_DocumentControlTypeId.0
        {
            continue;
        }
        if el.area < 400 {
            continue;
        }
        best = match best {
            None => Some(el),
            Some(cur) => {
                // Prefer Edit elements lower in the window (typical chat input bar).
                let score_el = el.cy as i64 + if el.control_type == UIA_EditControlTypeId.0 { 160 } else { 0 };
                let score_cur = cur.cy as i64 + if cur.control_type == UIA_EditControlTypeId.0 { 160 } else { 0 };
                if score_el >= score_cur {
                    Some(el)
                } else {
                    Some(cur)
                }
            }
        };
    }
    best.map(|e| (e.cx, e.cy))
}

/// Returns the matched risk keyword if the screen text looks destructive or financial.
pub fn detect_high_risk_text(text: &str) -> Option<&'static str> {
    let lower = text.to_lowercase();
    const RISKS: &[&str] = &[
        "rm -rf",
        "format drive",
        "permanent delete",
        "confirm delete",
        "uninstall",
        "credit card",
        "payment required",
        "complete purchase",
        "永久删除",
        "确认删除",
        "格式化磁盘",
        "清空回收站",
        "立即支付",
        "确认付款",
        "转账",
    ];
    RISKS.iter().copied().find(|k| lower.contains(k))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn high_risk_detector_flags_destructive_and_payment_prompts() {
        assert!(detect_high_risk_text("Running cargo test... all passed").is_none());
        assert_eq!(
            detect_high_risk_text("Warning: confirm delete all files"),
            Some("confirm delete")
        );
        assert_eq!(
            detect_high_risk_text("请确认付款 ¥199"),
            Some("确认付款")
        );
    }
}
