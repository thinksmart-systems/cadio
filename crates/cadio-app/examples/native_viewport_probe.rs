//! Mac hardware acceptance driver. Runs the public product entry point unchanged.
//! The parent can post real AppKit mouse events to this process's own window
//! through stdin. No input service or test hook is linked into a shipped binary.
#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    use dispatch2::DispatchQueue;
    use nsh_platform_macos::{
        objc2::MainThreadMarker,
        objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags, NSEventType},
        objc2_foundation::{NSPoint, NSProcessInfo, NSSize},
    };
    use std::{io::BufRead, path::PathBuf};
    std::thread::spawn(|| {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            let parts: Vec<_> = line.split_whitespace().collect();
            let [kind, number, x, y] = parts.as_slice() else {
                continue;
            };
            if *kind == "key" {
                // Transport an AppKit key and its actual logical character to this test
                // process's own window. Never activate another app or send global events.
                let Ok(number) = number.parse::<isize>() else {
                    continue;
                };
                let (code, flags, chars) = match (*x, *y) {
                    ("document-end", "-") => {
                        (125, NSEventModifierFlags::Command, "\u{f701}".to_owned())
                    }
                    ("select-left", "-") => {
                        (123, NSEventModifierFlags::Shift, "\u{f702}".to_owned())
                    }
                    ("apply", "-") => (36, NSEventModifierFlags::Command, "\r".to_owned()),
                    ("input", hex) => {
                        let Some(ch) = u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
                        else {
                            continue;
                        };
                        (0, NSEventModifierFlags::empty(), ch.to_string())
                    }
                    _ => continue,
                };
                DispatchQueue::main().exec_async(move ||{
                    use nsh_platform_macos::objc2_foundation::NSString;
                    let Some(mtm) = MainThreadMarker::new() else { return };
                let app = NSApplication::sharedApplication(mtm);
                    let Some(window)=app.windowWithWindowNumber(number) else{return};
                    let value=NSString::from_str(&chars);
                    let make=NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode;
                    for phase in [NSEventType::KeyDown,NSEventType::KeyUp] {
                        if let Some(event)=make(phase,NSPoint::new(0.,0.),flags,NSProcessInfo::processInfo().systemUptime(),window.windowNumber(),None,&value,&value,false,code) {
                            app.postEvent_atStart(&event,false);
                        }
                    }
                });
                continue;
            }
            let inspect_surface = *kind == "surface";
            let kind = match *kind {
                "surface" | "size" => None,
                "down" => Some(NSEventType::LeftMouseDown),
                "up" => Some(NSEventType::LeftMouseUp),
                _ => continue,
            };
            let (Ok(number), Ok(x), Ok(y)) =
                (number.parse::<isize>(), x.parse::<f64>(), y.parse::<f64>())
            else {
                continue;
            };
            DispatchQueue::main().exec_async(move || {
                let Some(mtm) = MainThreadMarker::new() else { return };
                let app = NSApplication::sharedApplication(mtm);
                let Some(window)=app.windowWithWindowNumber(number) else {return};
                if inspect_surface {
                    if let Some(layer) = window.contentView().and_then(|v| v.layer()) {
                        let found = viewport_surface(&layer,x,y,window.backingScaleFactor());
                        eprintln!("CADIO_PROBE IOSurface={found}");
                    }
                    return;
                }
                let Some(kind)=kind else {
                    window.setContentSize(NSSize::new(x,y));
                    return;
                };
                let local=NSPoint::new(x,window.frame().size.height-y);
                let make=NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure;
                let pressure=if kind==NSEventType::LeftMouseDown{1.}else{0.};
                if let Some(event)=make(kind,local,NSEventModifierFlags::empty(),NSProcessInfo::processInfo().systemUptime(),window.windowNumber(),None,0,1,pressure){
                    app.postEvent_atStart(&event,false);
                }
            });
        }
    });
    cadio_app::shell_nsh::launch(cadio_app::shell_nsh::LaunchOptions {
        path: std::env::args_os().nth(1).map(PathBuf::from),
        ..Default::default()
    })
}

/// The compositor can also display a CGImage. Match both the mounted viewport
/// bounds and the dynamic Objective-C type of the object held by its layer.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn viewport_surface(layer: &objc2_quartz_core::CALayer, w: f64, h: f64, scale: f64) -> bool {
    use nsh_platform_macos::objc2::runtime::AnyClass;
    let size = layer.bounds().size;
    if (size.width - w).abs() <= 1. / scale && (size.height - h).abs() <= 1. / scale {
        // Main queue; CALayer retains its contents during this read. Restrict the
        // type comparison to the Objective-C class hierarchy; no pixel data is mapped.
        if let (Some(obj), Some(class)) = (unsafe { layer.contents() }, AnyClass::get(c"IOSurface"))
            && std::iter::successors(Some(obj.class()), |c| c.superclass()).any(|c| c == class)
        {
            return true;
        }
    }
    // Main queue; the array contains CALayers as prescribed by the CALayer API.
    unsafe { layer.sublayers() }
        .is_some_and(|sub| sub.iter().any(|v| viewport_surface(&v, w, h, scale)))
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("native_viewport_probe requires macOS and a logged-in WindowServer");
    std::process::exit(2)
}
