//! The unsafe calls for Mac computer control: calls into macOS's accessibility API
//! (ApplicationServices) and in-memory capture (CoreGraphics and ScreenCaptureKit).
//!
//! Every pointer from a `Copy` or `Create` function is owned and handed straight to a
//! core-foundation wrapper (`wrap_under_create_rule`), which releases it when dropped. Nothing here
//! keeps a raw pointer past the call that produced it. `Element` is not `Send`: use it on one thread.
#![allow(unsafe_code)]

use super::{App, Window};
use core_foundation::array::{CFArray, CFArrayRef};
use core_foundation::base::{CFType, CFTypeRef, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::data::{CFData, CFDataRef};
use core_foundation::number::CFNumber;
use core_foundation::string::{CFString, CFStringRef};
use core_graphics::geometry::{CGPoint, CGRect, CGSize};
use std::ffi::c_void;

unsafe extern "C" {
    fn chausar_process_start(pid: i32) -> u64;
}

pub fn process_start(pid: i32) -> Option<u64> {
    // SAFETY: a scalar PID in, a scalar timestamp or zero out.
    let stamp = unsafe { chausar_process_start(pid) };
    (stamp != 0).then_some(stamp)
}

type AXError = i32;
const AX_OK: AXError = 0;
const AX_VALUE_CGPOINT: u32 = 1;
const AX_VALUE_CGSIZE: u32 = 2;

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Pair {
    a: f64,
    b: f64,
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXUIElementCreateApplication(pid: i32) -> CFTypeRef;
    fn AXUIElementCreateSystemWide() -> CFTypeRef;
    fn AXUIElementCopyAttributeValue(e: CFTypeRef, attr: CFStringRef, value: *mut CFTypeRef) -> AXError;
    fn AXUIElementSetAttributeValue(e: CFTypeRef, attr: CFStringRef, value: CFTypeRef) -> AXError;
    fn AXUIElementPerformAction(e: CFTypeRef, action: CFStringRef) -> AXError;
    fn AXUIElementCopyElementAtPosition(e: CFTypeRef, x: f32, y: f32, out: *mut CFTypeRef) -> AXError;
    fn AXUIElementGetPid(e: CFTypeRef, pid: *mut i32) -> AXError;
    fn AXValueGetValue(v: CFTypeRef, kind: u32, out: *mut c_void) -> bool;
}
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGEventSourceFlagsState(state: i32) -> u64;
}

/// The modifier keys held down on the keyboard right now (`CGEventFlags` bits).
pub fn modifiers_held() -> u64 {
    // SAFETY: plain value argument (kCGEventSourceStateHIDSystemState = 1); returns a bit mask.
    unsafe { CGEventSourceFlagsState(1) }
}

/// Whether this process may use the accessibility API (and post input events).
pub fn accessibility_trusted() -> bool {
    // SAFETY: no arguments; reads the process's permission state.
    unsafe { AXIsProcessTrusted() }
}
/// Whether this process may capture the screen. Never prompts.
pub fn screen_capture_allowed() -> bool {
    // SAFETY: no arguments; reads the process's permission state.
    unsafe { CGPreflightScreenCaptureAccess() }
}

/// One accessibility element.
#[derive(Clone)]
pub struct Element(CFType);

impl Element {
    fn owned(p: CFTypeRef) -> Option<Element> {
        if p.is_null() {
            return None;
        }
        // SAFETY: `p` came from a Create or Copy function, so we own one reference to it.
        Some(Element(unsafe { CFType::wrap_under_create_rule(p) }))
    }
    pub fn application(pid: i32) -> Option<Element> {
        // SAFETY: plain value argument; returns an owned reference or null.
        Element::owned(unsafe { AXUIElementCreateApplication(pid) })
    }
    pub fn system_wide() -> Option<Element> {
        // SAFETY: no arguments; returns an owned reference or null.
        Element::owned(unsafe { AXUIElementCreateSystemWide() })
    }
    pub fn attr(&self, name: &str) -> Option<CFType> {
        let key = CFString::new(name);
        let mut out: CFTypeRef = std::ptr::null();
        // SAFETY: valid element and key for the duration of the call; `out` receives an owned
        // reference on success, which is wrapped at once.
        let err = unsafe {
            AXUIElementCopyAttributeValue(self.0.as_CFTypeRef(), key.as_concrete_TypeRef(), &mut out)
        };
        if err != AX_OK || out.is_null() {
            return None;
        }
        // SAFETY: owned reference from a Copy function.
        Some(unsafe { CFType::wrap_under_create_rule(out) })
    }
    pub fn string(&self, name: &str) -> Option<String> {
        let v = self.attr(name)?;
        if let Some(s) = v.downcast::<CFString>() {
            return Some(s.to_string());
        }
        if let Some(n) = v.downcast::<CFNumber>() {
            return n
                .to_f64()
                .map(|f| if f.fract() == 0.0 { format!("{}", f as i64) } else { f.to_string() });
        }
        v.downcast::<CFBoolean>().map(|b| bool::from(b).to_string())
    }
    pub fn bool(&self, name: &str) -> Option<bool> {
        self.attr(name)?.downcast::<CFBoolean>().map(bool::from)
    }
    /// An attribute whose value is itself an element.
    pub fn element(&self, name: &str) -> Option<Element> {
        self.attr(name).map(Element)
    }
    pub fn children(&self) -> Vec<Element> {
        self.elements("AXChildren")
    }
    pub fn elements(&self, name: &str) -> Vec<Element> {
        let Some(v) = self.attr(name) else { return vec![] };
        if v.type_of() != CFArray::<CFType>::type_id() {
            return vec![];
        }
        // SAFETY: the type was checked above; we take our own reference to the array.
        let arr: CFArray<CFType> = unsafe { CFArray::wrap_under_get_rule(v.as_CFTypeRef() as CFArrayRef) };
        arr.iter().map(|e| Element(e.clone())).collect()
    }
    fn pair(&self, name: &str, kind: u32) -> Option<(f64, f64)> {
        let v = self.attr(name)?;
        let mut p = Pair::default();
        // SAFETY: AXValueGetValue writes a CGPoint or CGSize (two f64) into `p`, which is that size.
        let ok = unsafe { AXValueGetValue(v.as_CFTypeRef(), kind, &mut p as *mut Pair as *mut c_void) };
        ok.then_some((p.a, p.b))
    }
    /// Top-left and size in screen points.
    pub fn frame(&self) -> Option<(f64, f64, f64, f64)> {
        let (x, y) = self.pair("AXPosition", AX_VALUE_CGPOINT)?;
        let (w, h) = self.pair("AXSize", AX_VALUE_CGSIZE)?;
        Some((x, y, w, h))
    }
    pub fn perform(&self, action: &str) -> bool {
        let a = CFString::new(action);
        // SAFETY: valid element and string for the call.
        unsafe { AXUIElementPerformAction(self.0.as_CFTypeRef(), a.as_concrete_TypeRef()) == AX_OK }
    }
    pub fn set_bool(&self, name: &str, value: bool) -> bool {
        let k = CFString::new(name);
        let v = CFBoolean::from(value);
        // SAFETY: valid element, key and value for the call; nothing is retained by us.
        unsafe {
            AXUIElementSetAttributeValue(self.0.as_CFTypeRef(), k.as_concrete_TypeRef(), v.as_CFTypeRef())
                == AX_OK
        }
    }
    pub fn set_string(&self, name: &str, value: &str) -> bool {
        let k = CFString::new(name);
        let v = CFString::new(value);
        // SAFETY: as above.
        unsafe {
            AXUIElementSetAttributeValue(self.0.as_CFTypeRef(), k.as_concrete_TypeRef(), v.as_CFTypeRef())
                == AX_OK
        }
    }
    pub fn at(&self, x: f64, y: f64) -> Option<Element> {
        let mut out: CFTypeRef = std::ptr::null();
        // SAFETY: valid element; `out` receives an owned reference on success.
        let err =
            unsafe { AXUIElementCopyElementAtPosition(self.0.as_CFTypeRef(), x as f32, y as f32, &mut out) };
        if err != AX_OK {
            return None;
        }
        Element::owned(out)
    }
    pub fn pid(&self) -> Option<i32> {
        let mut pid = 0;
        // SAFETY: valid element; writes one i32.
        let err = unsafe { AXUIElementGetPid(self.0.as_CFTypeRef(), &mut pid) };
        (err == AX_OK).then_some(pid)
    }
}

/// Front to back. Keep unshareable windows in the list so that an
/// implicit choice of the first window can never skip to the next one.
pub fn windows() -> Vec<(Window, bool)> {
    use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
    use core_graphics::window::{
        copy_window_info, kCGNullWindowID, kCGWindowListExcludeDesktopElements,
        kCGWindowListOptionOnScreenOnly,
    };
    let Some(list) = copy_window_info(
        kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements,
        kCGNullWindowID,
    ) else {
        return vec![];
    };
    let num = |d: &CFDictionary<CFString, CFType>, k: &str| {
        d.find(CFString::new(k)).and_then(|v| v.downcast::<CFNumber>()).and_then(|n| n.to_f64())
    };
    let text = |d: &CFDictionary<CFString, CFType>, k: &str| {
        d.find(CFString::new(k)).and_then(|v| v.downcast::<CFString>()).map(|s| s.to_string())
    };
    let mut out = Vec::new();
    for item in list.iter() {
        let p = *item as CFDictionaryRef;
        if p.is_null() {
            continue;
        }
        // SAFETY: each entry of the window list is a CFDictionary with string keys; we take our
        // own reference to it.
        let d: CFDictionary<CFString, CFType> = unsafe { CFDictionary::wrap_under_get_rule(p) };
        let bounds = d.find(CFString::new("kCGWindowBounds")).and_then(|b| {
            if b.type_of() != CFDictionary::<CFString, CFType>::type_id() {
                return None;
            }
            // SAFETY: the type was checked above.
            let b: CFDictionary<CFString, CFType> =
                unsafe { CFDictionary::wrap_under_get_rule(b.as_CFTypeRef() as CFDictionaryRef) };
            Some([num(&b, "X")?, num(&b, "Y")?, num(&b, "Width")?, num(&b, "Height")?])
        });
        let window = Window {
            id: num(&d, "kCGWindowNumber").unwrap_or_default() as u32,
            pid: num(&d, "kCGWindowOwnerPID").unwrap_or_default() as i32,
            app: text(&d, "kCGWindowOwnerName").unwrap_or_default(),
            title: text(&d, "kCGWindowName").filter(|s| !s.is_empty()),
            bounds: bounds.unwrap_or_default(),
            layer: num(&d, "kCGWindowLayer").unwrap_or(-1.0) as i64,
        };
        let shareable = matches!(num(&d, "kCGWindowSharingState"), Some(1.0 | 2.0));
        out.push((window, shareable));
    }
    out
}

unsafe extern "C" {
    fn ChausarCopyWindowPNG(
        id: u32,
        pid: i32,
        bounds: CGRect,
        bundle: CFStringRef,
        title: CFStringRef,
    ) -> CFDataRef;
    fn ChausarCopyRegionPNG(bounds: CGRect) -> CFDataRef;
}

fn rectangle([x, y, w, h]: [f64; 4]) -> Option<CGRect> {
    (w > 0. && h > 0. && [x, y, x + w, y + h].into_iter().all(f64::is_finite))
        .then(|| CGRect::new(&CGPoint::new(x, y), &CGSize::new(w, h)))
}

// SAFETY: callers pass a retained CFData from a Copy function, or null.
unsafe fn png(data: CFDataRef) -> Option<Vec<u8>> {
    if data.is_null() {
        return None;
    }
    // SAFETY: take ownership of the one retained reference.
    let data = unsafe { CFData::wrap_under_create_rule(data) };
    data.starts_with(b"\x89PNG\r\n\x1a\n").then(|| data.bytes().to_vec())
}

pub fn window_png(app: &App, window: &Window) -> Option<Vec<u8>> {
    let bounds = rectangle(window.bounds)?;
    let current = || {
        let mut found = windows().into_iter().filter(|(w, _)| w.id == window.id);
        matches!(found.next(), Some((w, true)) if w == *window) && found.next().is_none()
    };
    if !window.belongs_to(app) || !current() {
        return None;
    }
    let bundle = CFString::new(app.bundle_id.as_deref().unwrap_or_default());
    let title = CFString::new(window.title.as_deref().unwrap_or_default());
    // SAFETY: both strings live through the synchronous call. No callback
    // borrows Rust memory. The bridge returns owned data or null.
    let bytes = unsafe {
        png(ChausarCopyWindowPNG(
            window.id,
            app.pid,
            bounds,
            bundle.as_concrete_TypeRef(),
            title.as_concrete_TypeRef(),
        ))
    }?;
    (screen_capture_allowed() && current()).then_some(bytes)
}

pub fn region_png(area: [f64; 4]) -> Option<Vec<u8>> {
    let bounds = rectangle(area)?;
    // SAFETY: value argument only. The bridge returns owned data or null.
    unsafe { png(ChausarCopyRegionPNG(bounds)) }
}
