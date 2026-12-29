//! Native macOS Liquid Glass (`NSGlassEffectView` on macOS 26+ with
//! `NSVisualEffectView` fallback), non-activating floating overlay panel
//! configuration, CoreAudio mute, and Accessibility checks.

use crate::settings::Theme;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::{class, msg_send, sel};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::ffi::c_void;
use std::sync::mpsc;

#[link(name = "System", kind = "dylib")]
extern "C" {
    static _dispatch_main_q: c_void;
    fn dispatch_async_f(
        queue: *const c_void,
        context: *mut c_void,
        work: extern "C" fn(*mut c_void),
    );
    fn pthread_main_np() -> i32;
}

extern "C" fn run_boxed_closure(ctx: *mut c_void) {
    let closure = unsafe { Box::from_raw(ctx as *mut Box<dyn FnOnce() + Send>) };
    closure();
}

/// Schedule a closure on the macOS main dispatch queue (runs on the next runloop
/// turn, safely outside any active GPUI `App` borrow).
pub fn run_on_main_async(f: impl FnOnce() + Send + 'static) {
    let boxed: Box<Box<dyn FnOnce() + Send>> = Box::new(Box::new(f));
    let raw = Box::into_raw(boxed) as *mut c_void;
    unsafe {
        let queue = &_dispatch_main_q as *const c_void;
        dispatch_async_f(queue, raw, run_boxed_closure);
    }
}

/// Run a closure on the macOS main thread and wait for its result (runs inline
/// if already on the main thread). Required for Carbon/TIS/Enigo APIs on macOS.
pub fn run_on_main_sync<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    if unsafe { pthread_main_np() } != 0 {
        return f();
    }
    let (tx, rx) = mpsc::sync_channel(1);
    run_on_main_async(move || {
        let _ = tx.send(f());
    });
    rx.recv().expect("macOS main queue dropped closure")
}

/// Returns true on macOS 26+ where AppKit provides native `NSGlassEffectView`.
pub fn supports_liquid_glass() -> bool {
    AnyClass::get(c"NSGlassEffectView").is_some()
}

/// Configure the main Handy window for macOS 26 Liquid Glass vibrancy.
pub fn apply_main_window_glass(window: &gpui::Window) {
    let Some(ns_view) = ns_view_from_window(window) else {
        return;
    };
    unsafe {
        let ns_window: *mut AnyObject = msg_send![ns_view, window];
        if ns_window.is_null() {
            return;
        }
        // Subtle shadow + transparent titlebar blending seamlessly into the glass sidebar.
        let _: () = msg_send![ns_window, setHasShadow: Bool::YES];
        let _: () = msg_send![ns_window, setTitlebarAppearsTransparent: Bool::YES];
        let _: () = msg_send![ns_window, setMovableByWindowBackground: Bool::NO];

        // On macOS 26+ Tahoe, attach a real NSGlassEffectView behind the GPUI Metal view.
        if let Some(glass_cls) = AnyClass::get(c"NSGlassEffectView") {
            let content_view: *mut AnyObject = msg_send![ns_window, contentView];
            if !content_view.is_null() {
                let bounds: NSRect = msg_send![content_view, bounds];
                let glass: *mut AnyObject = msg_send![glass_cls, alloc];
                let glass: *mut AnyObject = msg_send![glass, initWithFrame: bounds];
                if !glass.is_null() {
                    // NSViewWidthSizable | NSViewHeightSizable = 2 | 16 = 18
                    let _: () = msg_send![glass, setAutoresizingMask: 18usize];
                    let has_radius: Bool =
                        msg_send![glass, respondsToSelector: sel!(setCornerRadius:)];
                    if has_radius.as_bool() {
                        let _: () = msg_send![glass, setCornerRadius: 16.0f64];
                    }
                    // Insert underneath all subviews so Metal UI renders cleanly on top.
                    // NSWindowOrderingMode::Below = -1
                    let _: () = msg_send![
                        content_view,
                        addSubview: glass,
                        positioned: -1isize,
                        relativeTo: std::ptr::null::<AnyObject>()
                    ];
                    let _: *mut AnyObject = msg_send![glass, autorelease];
                }
            }
        }
    }
}

/// Configure the floating recording overlay window as a non-activating macOS
/// Liquid Glass capsule that stays above full-screen apps and all Spaces.
pub fn apply_overlay_panel_glass(window: &gpui::Window, corner_radius: f64) {
    let Some(ns_view) = ns_view_from_window(window) else {
        return;
    };
    unsafe {
        let ns_window: *mut AnyObject = msg_send![ns_view, window];
        if ns_window.is_null() {
            return;
        }
        // NSStatusWindowLevel = 25 (floats above normal windows and fullscreen apps).
        let _: () = msg_send![ns_window, setLevel: 25isize];
        // CanJoinAllSpaces (1 << 0) | Stationary (1 << 4) | FullScreenAuxiliary (1 << 8)
        let behavior: usize = (1 << 0) | (1 << 4) | (1 << 8);
        let _: () = msg_send![ns_window, setCollectionBehavior: behavior];
        let _: () = msg_send![ns_window, setHidesOnDeactivate: Bool::NO];
        let has_glass = AnyClass::get(c"NSGlassEffectView").is_some();
        let _: () =
            msg_send![ns_window, setHasShadow: if has_glass { Bool::YES } else { Bool::NO }];
        let _: () = msg_send![ns_window, setOpaque: Bool::NO];

        // Clear window background so capsule corners are 100% crisp.
        let clear: *mut AnyObject = msg_send![class!(NSColor), clearColor];
        let _: () = msg_send![ns_window, setBackgroundColor: clear];

        // Attach NSGlassEffectView (macOS 26) or rounded NSVisualEffectView behind Metal view.
        let content_view: *mut AnyObject = msg_send![ns_window, contentView];
        if !content_view.is_null() {
            let bounds: NSRect = msg_send![content_view, bounds];
            if let Some(glass_cls) = AnyClass::get(c"NSGlassEffectView") {
                let glass: *mut AnyObject = msg_send![glass_cls, alloc];
                let glass: *mut AnyObject = msg_send![glass, initWithFrame: bounds];
                if !glass.is_null() {
                    let _: () = msg_send![glass, setAutoresizingMask: 18usize];
                    let has_radius: Bool =
                        msg_send![glass, respondsToSelector: sel!(setCornerRadius:)];
                    if has_radius.as_bool() {
                        let _: () = msg_send![glass, setCornerRadius: corner_radius];
                    }
                    let _: () = msg_send![
                        content_view,
                        addSubview: glass,
                        positioned: -1isize,
                        relativeTo: std::ptr::null::<AnyObject>()
                    ];
                    let _: *mut AnyObject = msg_send![glass, autorelease];
                }
            } else {
                let vef: *mut AnyObject = msg_send![class!(NSVisualEffectView), alloc];
                let vef: *mut AnyObject = msg_send![vef, initWithFrame: bounds];
                if !vef.is_null() {
                    let _: () = msg_send![vef, setAutoresizingMask: 18usize];
                    // Material HUDWindow = 13, BlendingMode BehindWindow = 0, State Active = 1
                    let _: () = msg_send![vef, setMaterial: 13isize];
                    let _: () = msg_send![vef, setBlendingMode: 0isize];
                    let _: () = msg_send![vef, setState: 1isize];
                    let _: () = msg_send![vef, setWantsLayer: Bool::YES];
                    let layer: *mut AnyObject = msg_send![vef, layer];
                    if !layer.is_null() {
                        let _: () = msg_send![layer, setCornerRadius: corner_radius];
                        let _: () = msg_send![layer, setMasksToBounds: Bool::YES];
                    }
                    let _: () = msg_send![
                        content_view,
                        addSubview: vef,
                        positioned: -1isize,
                        relativeTo: std::ptr::null::<AnyObject>()
                    ];
                    let _: *mut AnyObject = msg_send![vef, autorelease];
                }
            }
        }
    }
}

/// Show or hide an existing GPUI window without activating the application.
/// Dispatched asynchronously onto the main queue so AppKit notifications never
/// re-enter GPUI while `App` is mutably borrowed.
pub fn set_window_visible_no_activate(window: &gpui::Window, visible: bool) {
    let Some(ns_view) = ns_view_from_window(window) else {
        return;
    };
    unsafe {
        let ns_window: *mut AnyObject = msg_send![ns_view, window];
        if ns_window.is_null() {
            return;
        }
        let _: *mut AnyObject = msg_send![ns_window, retain];
        let win_addr = ns_window as usize;
        run_on_main_async(move || {
            let win = win_addr as *mut AnyObject;
            if visible {
                let _: () = msg_send![win, orderFrontRegardless];
            } else {
                let _: () = msg_send![win, orderOut: std::ptr::null::<AnyObject>()];
            }
            let _: () = msg_send![win, release];
        });
    }
}

/// Reposition and resize the floating overlay centered horizontally at top or bottom
/// of the screen currently containing the mouse cursor.
/// Dispatched asynchronously onto the main queue so `windowDidResize:` never
/// re-enters GPUI's `App` borrow.
pub fn position_overlay_on_active_screen(
    window: &gpui::Window,
    width: f64,
    height: f64,
    top: bool,
    corner_radius: f64,
) {
    let Some(ns_view) = ns_view_from_window(window) else {
        return;
    };
    unsafe {
        let ns_window: *mut AnyObject = msg_send![ns_view, window];
        if ns_window.is_null() {
            return;
        }
        let _: *mut AnyObject = msg_send![ns_window, retain];
        let win_addr = ns_window as usize;
        run_on_main_async(move || {
            let win = win_addr as *mut AnyObject;
            // Sync native NSGlassEffectView / NSVisualEffectView corner radius with current pill size.
            let content_view: *mut AnyObject = msg_send![win, contentView];
            if !content_view.is_null() {
                let subviews: *mut AnyObject = msg_send![content_view, subviews];
                if !subviews.is_null() {
                    let sub_count: usize = msg_send![subviews, count];
                    for i in 0..sub_count {
                        let sub: *mut AnyObject = msg_send![subviews, objectAtIndex: i];
                        let has_radius: Bool =
                            msg_send![sub, respondsToSelector: sel!(setCornerRadius:)];
                        if has_radius.as_bool() {
                            let _: () = msg_send![sub, setCornerRadius: corner_radius];
                        }
                    }
                }
            }

            let mouse: NSPoint = msg_send![class!(NSEvent), mouseLocation];
            let screens: *mut AnyObject = msg_send![class!(NSScreen), screens];
            let count: usize = msg_send![screens, count];
            let mut target_frame: Option<NSRect> = None;
            for i in 0..count {
                let screen: *mut AnyObject = msg_send![screens, objectAtIndex: i];
                let frame: NSRect = msg_send![screen, frame];
                if mouse.x >= frame.origin.x
                    && mouse.x <= frame.origin.x + frame.size.width
                    && mouse.y >= frame.origin.y
                    && mouse.y <= frame.origin.y + frame.size.height
                {
                    let visible: NSRect = msg_send![screen, visibleFrame];
                    target_frame = Some(visible);
                    break;
                }
            }
            let visible = target_frame.unwrap_or_else(|| {
                let main: *mut AnyObject = msg_send![class!(NSScreen), mainScreen];
                msg_send![main, visibleFrame]
            });

            let clamped_h = height.min((visible.size.height - 48.0).max(92.0));
            let x = visible.origin.x + (visible.size.width - width) / 2.0;
            let y = if top {
                visible.origin.y + visible.size.height - clamped_h - 20.0
            } else {
                visible.origin.y + 24.0
            };
            let rect = NSRect::new(NSPoint::new(x, y), NSSize::new(width, clamped_h));
            let _: () = msg_send![win, setFrame: rect, display: Bool::YES, animate: Bool::NO];
            let _: () = msg_send![win, release];
        });
    }
}

/// Returns the visible height (minus menu bar & Dock) of the screen containing the mouse cursor.
pub fn active_screen_visible_height() -> f64 {
    unsafe {
        let mouse: NSPoint = msg_send![class!(NSEvent), mouseLocation];
        let screens: *mut AnyObject = msg_send![class!(NSScreen), screens];
        if !screens.is_null() {
            let count: usize = msg_send![screens, count];
            for i in 0..count {
                let screen: *mut AnyObject = msg_send![screens, objectAtIndex: i];
                let frame: NSRect = msg_send![screen, frame];
                if mouse.x >= frame.origin.x
                    && mouse.x <= frame.origin.x + frame.size.width
                    && mouse.y >= frame.origin.y
                    && mouse.y <= frame.origin.y + frame.size.height
                {
                    let visible: NSRect = msg_send![screen, visibleFrame];
                    return visible.size.height;
                }
            }
        }
        let main: *mut AnyObject = msg_send![class!(NSScreen), mainScreen];
        if !main.is_null() {
            let visible: NSRect = msg_send![main, visibleFrame];
            return visible.size.height;
        }
    }
    800.0
}

/// Show & focus the main application window (also unhiding the app if needed).
/// Dispatched asynchronously onto the main queue to avoid GPUI `App` borrow re-entrancy.
pub fn show_and_focus_main_window(window: &gpui::Window) {
    let Some(ns_view) = ns_view_from_window(window) else {
        return;
    };
    unsafe {
        let ns_window: *mut AnyObject = msg_send![ns_view, window];
        if ns_window.is_null() {
            return;
        }
        let _: *mut AnyObject = msg_send![ns_window, retain];
        let win_addr = ns_window as usize;
        run_on_main_async(move || {
            let win = win_addr as *mut AnyObject;
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let _: () = msg_send![app, activateIgnoringOtherApps: Bool::YES];
            let _: () = msg_send![win, makeKeyAndOrderFront: std::ptr::null::<AnyObject>()];
            let _: () = msg_send![win, release];
        });
    }
}

/// Sync native macOS `NSWindow.appearance` with the chosen Handy theme so
/// `NSGlassEffectView` / `NSVisualEffectView` switches cleanly between Light Aqua
/// and Dark Aqua glass regardless of the host macOS appearance.
pub fn set_window_appearance(window: &gpui::Window, theme: Theme) {
    let Some(ns_view) = ns_view_from_window(window) else {
        return;
    };
    unsafe {
        let ns_window: *mut AnyObject = msg_send![ns_view, window];
        if ns_window.is_null() {
            return;
        }
        let _: *mut AnyObject = msg_send![ns_window, retain];
        let win_addr = ns_window as usize;
        run_on_main_async(move || {
            let win = win_addr as *mut AnyObject;
            let appearance: *mut AnyObject = match theme {
                Theme::System => std::ptr::null_mut(),
                Theme::Light => {
                    let name = objc2_foundation::NSString::from_str("NSAppearanceNameAqua");
                    msg_send![class!(NSAppearance), appearanceNamed: &*name]
                }
                Theme::Dark => {
                    let name = objc2_foundation::NSString::from_str("NSAppearanceNameDarkAqua");
                    msg_send![class!(NSAppearance), appearanceNamed: &*name]
                }
            };
            let _: () = msg_send![win, setAppearance: appearance];
            let _: () = msg_send![win, release];
        });
    }
}

/// Update macOS activation policy (Accessory = menu bar only, Regular = Dock icon).
pub fn set_dock_icon_visible(visible: bool) {
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        if !app.is_null() {
            // Regular = 0, Accessory = 1
            let policy: isize = if visible { 0 } else { 1 };
            let _: Bool = msg_send![app, setActivationPolicy: policy];
        }
    }
}

const APP_ICON_PNG: &[u8] = include_bytes!("../../src-tauri/icons/icon.png");

/// Explicitly set the macOS Dock & Cmd+Tab icon from embedded Handy artwork.
/// Works both inside `Handy.app` and when launched directly via `cargo run`.
pub fn set_application_dock_icon() {
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        if app.is_null() {
            return;
        }
        let data: *mut AnyObject = msg_send![
            class!(NSData),
            dataWithBytes: APP_ICON_PNG.as_ptr() as *const c_void,
            length: APP_ICON_PNG.len()
        ];
        if data.is_null() {
            return;
        }
        let image: *mut AnyObject = msg_send![class!(NSImage), alloc];
        let image: *mut AnyObject = msg_send![image, initWithData: data];
        if !image.is_null() {
            let _: () = msg_send![app, setApplicationIconImage: image];
            let _: *mut AnyObject = msg_send![image, autorelease];
        }
    }
}

/// Read the primary macOS UI language from `[NSLocale preferredLanguages]` (e.g. `"ru-BY"`).
pub fn system_preferred_language() -> Option<String> {
    unsafe {
        let langs: *mut AnyObject = msg_send![class!(NSLocale), preferredLanguages];
        if langs.is_null() {
            return None;
        }
        let count: usize = msg_send![langs, count];
        if count == 0 {
            return None;
        }
        let first: *mut AnyObject = msg_send![langs, objectAtIndex: 0usize];
        if first.is_null() {
            return None;
        }
        let cstr: *const std::os::raw::c_char = msg_send![first, UTF8String];
        if cstr.is_null() {
            return None;
        }
        std::ffi::CStr::from_ptr(cstr)
            .to_str()
            .ok()
            .map(String::from)
    }
}

/// Check macOS Accessibility permission (required for global shortcuts & Cmd+V paste).
pub fn has_accessibility_permission() -> bool {
    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXIsProcessTrusted() -> bool;
    }
    unsafe { AXIsProcessTrusted() }
}

/// Open macOS Accessibility Settings pane.
pub fn open_accessibility_settings() {
    let _ = std::process::Command::new("open")
        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
        .spawn();
}

/// Open macOS Microphone Settings pane.
pub fn open_microphone_settings() {
    let _ = std::process::Command::new("open")
        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone")
        .spawn();
}

fn ns_view_from_window(window: &gpui::Window) -> Option<*mut AnyObject> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        RawWindowHandle::AppKit(appkit) => Some(appkit.ns_view.as_ptr().cast::<AnyObject>()),
        _ => None,
    }
}

/// Fast CoreAudio mute toggle (<1 ms vs ~140 ms via osascript).
pub fn set_system_output_mute(mute: bool) {
    #[repr(C)]
    struct PropertyAddress {
        selector: u32,
        scope: u32,
        element: u32,
    }
    const fn fourcc(code: &[u8; 4]) -> u32 {
        u32::from_be_bytes(*code)
    }
    #[link(name = "CoreAudio", kind = "framework")]
    extern "C" {
        fn AudioObjectGetPropertyData(
            object: u32,
            address: *const PropertyAddress,
            qualifier_size: u32,
            qualifier: *const c_void,
            data_size: *mut u32,
            data: *mut c_void,
        ) -> i32;
        fn AudioObjectSetPropertyData(
            object: u32,
            address: *const PropertyAddress,
            qualifier_size: u32,
            qualifier: *const c_void,
            data_size: u32,
            data: *const c_void,
        ) -> i32;
    }

    let dev_addr = PropertyAddress {
        selector: fourcc(b"dOut"),
        scope: fourcc(b"glob"),
        element: 0,
    };
    let mut device: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    let ok = unsafe {
        AudioObjectGetPropertyData(
            1,
            &dev_addr,
            0,
            std::ptr::null(),
            &mut size,
            (&mut device as *mut u32).cast(),
        ) == 0
            && device != 0
    };
    if ok {
        let mute_addr = PropertyAddress {
            selector: fourcc(b"mute"),
            scope: fourcc(b"outp"),
            element: 0,
        };
        let val = u32::from(mute);
        let status = unsafe {
            AudioObjectSetPropertyData(
                device,
                &mute_addr,
                0,
                std::ptr::null(),
                std::mem::size_of::<u32>() as u32,
                (&val as *const u32).cast(),
            )
        };
        if status == 0 {
            return;
        }
    }
    let script = format!(
        "set volume output muted {}",
        if mute { "true" } else { "false" }
    );
    let _ = std::process::Command::new("osascript")
        .args(["-e", &script])
        .output();
}
