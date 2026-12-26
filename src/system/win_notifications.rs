use std::time::Instant;
use windows::core::{w, VARIANT};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, TreeScope_Descendants, UIA_ControlTypePropertyId,
    UIA_TextControlTypeId,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetWindowRect, IsWindowVisible, ShowWindow, SW_HIDE,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WinNotification {
    pub app: String,
    pub title: String,
    pub body: String,
}

/// Watches native Windows 11 toast notification popups (`Windows.UI.Core.CoreWindow`)
/// with ~0% CPU overhead when idle, and extracts App/Title/Body via UI Automation.
pub struct WinNotificationWatcher {
    last_sig: String,
    last_seen: Option<Instant>,
    toast_was_visible: bool,
}

impl WinNotificationWatcher {
    pub fn new() -> Self {
        Self {
            last_sig: String::new(),
            last_seen: None,
            toast_was_visible: false,
        }
    }

    /// Checks if a new Windows toast notification appeared.
    /// When `hide_native_toast` is true, hides the native Windows toast banner after capturing it.
    pub fn poll(&mut self, enabled: bool, hide_native_toast: bool) -> Option<WinNotification> {
        if !enabled {
            self.toast_was_visible = false;
            return None;
        }

        let Some(hwnd) = find_visible_toast_hwnd() else {
            self.toast_was_visible = false;
            return None;
        };

        let notif = extract_toast_via_uia(hwnd)?;
        let sig = format!("{}|{}|{}", notif.app, notif.title, notif.body);

        let recently_same = self.last_sig == sig
            && self
                .last_seen
                .map(|t| t.elapsed().as_secs() < 6)
                .unwrap_or(false);

        if hide_native_toast {
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }

        if recently_same && self.toast_was_visible {
            return None;
        }

        self.last_sig = sig;
        self.last_seen = Some(Instant::now());
        self.toast_was_visible = true;
        Some(notif)
    }
}

/// Formats a captured Windows notification into a concise single-line banner for the Top Island.
pub fn format_notification_banner(n: &WinNotification, show_body: bool) -> String {
    let mut parts: Vec<&str> = Vec::new();
    let app = n.app.trim();
    let title = n.title.trim();
    let body = n.body.trim();

    if !app.is_empty() {
        parts.push(app);
    }
    if !title.is_empty() && !title.eq_ignore_ascii_case(app) {
        parts.push(title);
    }
    if show_body && !body.is_empty() && !body.eq_ignore_ascii_case(title) {
        parts.push(body);
    }

    let joined = if parts.is_empty() {
        "Nuova notifica".to_string()
    } else {
        parts.join(" · ")
    };

    truncate_chars(&joined, 56)
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i >= max_chars {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

fn find_visible_toast_hwnd() -> Option<HWND> {
    let titles = [
        w!("Nuova notifica"),
        w!("New notification"),
        w!("Notifica"),
        w!("Notification"),
    ];
    unsafe {
        for title in titles {
            if let Ok(hwnd) = FindWindowW(w!("Windows.UI.Core.CoreWindow"), title) {
                if !hwnd.0.is_null() && IsWindowVisible(hwnd).as_bool() {
                    let mut rc = windows::Win32::Foundation::RECT::default();
                    if GetWindowRect(hwnd, &mut rc).is_ok()
                        && (rc.right - rc.left) >= 120
                        && (rc.bottom - rc.top) >= 40
                    {
                        return Some(hwnd);
                    }
                }
            }
        }
    }
    None
}

fn extract_toast_via_uia(hwnd: HWND) -> Option<WinNotification> {
    unsafe {
        let uia: IUIAutomation =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
        let root = uia.ElementFromHandle(hwnd).ok()?;
        let cond = uia
            .CreatePropertyCondition(
                UIA_ControlTypePropertyId,
                &VARIANT::from(UIA_TextControlTypeId.0),
            )
            .ok()?;
        let elems = root.FindAll(TreeScope_Descendants, &cond).ok()?;
        let len = elems.Length().ok()?;

        let mut texts: Vec<String> = Vec::new();
        for i in 0..len.min(12) {
            if let Ok(el) = elems.GetElement(i) {
                if let Ok(name) = el.CurrentName() {
                    let s = name.to_string().trim().replace('\n', " ");
                    if !s.is_empty() && !is_system_chrome_label(&s) {
                        if !texts.iter().any(|t| t == &s) {
                            texts.push(s);
                        }
                    }
                }
            }
        }

        if texts.is_empty() {
            return None;
        }

        let (app, title, body) = match texts.len() {
            1 => (String::new(), texts[0].clone(), String::new()),
            2 => (texts[0].clone(), texts[1].clone(), String::new()),
            _ => (texts[0].clone(), texts[1].clone(), texts[2].clone()),
        };

        Some(WinNotification { app, title, body })
    }
}

fn is_system_chrome_label(s: &str) -> bool {
    let low = s.to_lowercase();
    matches!(
        low.as_str(),
        "chiudi" | "dismiss" | "impostazioni" | "settings" | "altro" | "more"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_notification_respects_show_body_and_truncates() {
        let n = WinNotification {
            app: "WhatsApp".to_string(),
            title: "Marco".to_string(),
            body: "Ciao, ci vediamo stasera alle 21 per una pizza?".to_string(),
        };
        let with_body = format_notification_banner(&n, true);
        assert!(with_body.starts_with("WhatsApp · Marco · Ciao"));

        let no_body = format_notification_banner(&n, false);
        assert_eq!(no_body, "WhatsApp · Marco");
    }
}
