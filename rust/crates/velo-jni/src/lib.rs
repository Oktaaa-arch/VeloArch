mod engine;

use engine::VeloEngine;
use jni::objects::{JByteArray, JClass, JObject, JString};
use jni::sys::{jboolean, jfloat, jint, jlong, jstring, JNI_TRUE};
use jni::JNIEnv;
use std::ffi::c_void;

extern "C" {
    fn ANativeWindow_fromSurface(env: *mut jni::sys::JNIEnv, surface: jni::sys::jobject)
        -> *mut c_void;
}

unsafe fn engine_from_handle<'a>(handle: jlong) -> Option<&'a VeloEngine> {
    if handle == 0 {
        None
    } else {
        Some(&*(handle as *const VeloEngine))
    }
}

fn jstr_to_string(env: &mut JNIEnv, s: JString) -> String {
    env.get_string(&s).map(|j| j.into()).unwrap_or_default()
}

fn string_to_jstr(env: &mut JNIEnv, s: &str) -> jstring {
    env.new_string(s)
        .map(|j| j.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
pub extern "system" fn Java_com_veloarch_terminal_nativebridge_VeloNative_nativeCreateEngine(
    mut env: JNIEnv,
    _cls: JClass,
    files_dir: JString,
    native_lib_dir: JString,
    font_bytes: JByteArray,
    density: jfloat,
) -> jlong {
    let files = jstr_to_string(&mut env, files_dir);
    let lib_dir = jstr_to_string(&mut env, native_lib_dir);
    let font = env.convert_byte_array(font_bytes).unwrap_or_default();
    let eng = Box::new(VeloEngine::new(files, lib_dir, font, density));
    Box::into_raw(eng) as jlong
}

#[no_mangle]
pub extern "system" fn Java_com_veloarch_terminal_nativebridge_VeloNative_nativeDestroyEngine(
    _env: JNIEnv,
    _cls: JClass,
    handle: jlong,
) {
    if handle != 0 {
        unsafe {
            drop(Box::from_raw(handle as *mut VeloEngine));
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_com_veloarch_terminal_nativebridge_VeloNative_nativeOnSurfaceCreated(
    env: JNIEnv,
    _cls: JClass,
    handle: jlong,
    surface: JObject,
    width: jint,
    height: jint,
) {
    let Some(eng) = (unsafe { engine_from_handle(handle) }) else {
        return;
    };
    let win = unsafe { ANativeWindow_fromSurface(env.get_raw(), surface.as_raw()) };
    if !win.is_null() {
        eng.attach_surface(win, width.max(1) as u32, height.max(1) as u32);
    }
}

#[no_mangle]
pub extern "system" fn Java_com_veloarch_terminal_nativebridge_VeloNative_nativeOnSurfaceChanged(
    _env: JNIEnv,
    _cls: JClass,
    handle: jlong,
    width: jint,
    height: jint,
) {
    if let Some(eng) = unsafe { engine_from_handle(handle) } {
        eng.resize_surface(width.max(1) as u32, height.max(1) as u32);
    }
}

#[no_mangle]
pub extern "system" fn Java_com_veloarch_terminal_nativebridge_VeloNative_nativeOnSurfaceDestroyed(
    _env: JNIEnv,
    _cls: JClass,
    handle: jlong,
) {
    if let Some(eng) = unsafe { engine_from_handle(handle) } {
        eng.detach_surface();
    }
}

#[no_mangle]
pub extern "system" fn Java_com_veloarch_terminal_nativebridge_VeloNative_nativeCreateTab(
    mut env: JNIEnv,
    _cls: JClass,
    handle: jlong,
    dns_csv: JString,
) -> jlong {
    let Some(eng) = (unsafe { engine_from_handle(handle) }) else {
        return 0;
    };
    let dns = jstr_to_string(&mut env, dns_csv);
    eng.create_tab(&dns).unwrap_or(0) as jlong
}

#[no_mangle]
pub extern "system" fn Java_com_veloarch_terminal_nativebridge_VeloNative_nativeCloseTab(
    _env: JNIEnv,
    _cls: JClass,
    handle: jlong,
    tab_id: jlong,
) {
    if let Some(eng) = unsafe { engine_from_handle(handle) } {
        eng.close_tab(tab_id as u64);
    }
}

#[no_mangle]
pub extern "system" fn Java_com_veloarch_terminal_nativebridge_VeloNative_nativeSelectTab(
    _env: JNIEnv,
    _cls: JClass,
    handle: jlong,
    tab_id: jlong,
) {
    if let Some(eng) = unsafe { engine_from_handle(handle) } {
        eng.select_tab(tab_id as u64);
    }
}

#[no_mangle]
pub extern "system" fn Java_com_veloarch_terminal_nativebridge_VeloNative_nativeGetTabCount(
    _env: JNIEnv,
    _cls: JClass,
    handle: jlong,
) -> jint {
    unsafe { engine_from_handle(handle) }
        .map(|e| e.tab_count() as jint)
        .unwrap_or(0)
}

#[no_mangle]
pub extern "system" fn Java_com_veloarch_terminal_nativebridge_VeloNative_nativeSplitActivePane(
    mut env: JNIEnv,
    _cls: JClass,
    handle: jlong,
    vertical: jboolean,
    dns_csv: JString,
) -> jlong {
    let Some(eng) = (unsafe { engine_from_handle(handle) }) else {
        return 0;
    };
    let dns = jstr_to_string(&mut env, dns_csv);
    eng.split_active_pane(vertical == JNI_TRUE, &dns)
        .unwrap_or(0) as jlong
}

#[no_mangle]
pub extern "system" fn Java_com_veloarch_terminal_nativebridge_VeloNative_nativeCloseActivePane(
    _env: JNIEnv,
    _cls: JClass,
    handle: jlong,
) {
    if let Some(eng) = unsafe { engine_from_handle(handle) } {
        eng.close_active_pane();
    }
}

#[no_mangle]
pub extern "system" fn Java_com_veloarch_terminal_nativebridge_VeloNative_nativeFocusPaneAt(
    _env: JNIEnv,
    _cls: JClass,
    handle: jlong,
    x: jfloat,
    y: jfloat,
) {
    if let Some(eng) = unsafe { engine_from_handle(handle) } {
        eng.focus_pane_at(x, y);
    }
}

#[no_mangle]
pub extern "system" fn Java_com_veloarch_terminal_nativebridge_VeloNative_nativeSendBytes(
    env: JNIEnv,
    _cls: JClass,
    handle: jlong,
    data: JByteArray,
) {
    let Some(eng) = (unsafe { engine_from_handle(handle) }) else {
        return;
    };
    if let Ok(bytes) = env.convert_byte_array(data) {
        eng.send_bytes(&bytes);
    }
}

#[no_mangle]
pub extern "system" fn Java_com_veloarch_terminal_nativebridge_VeloNative_nativeScroll(
    _env: JNIEnv,
    _cls: JClass,
    handle: jlong,
    delta_lines: jint,
) {
    if let Some(eng) = unsafe { engine_from_handle(handle) } {
        eng.scroll(delta_lines);
    }
}

#[no_mangle]
pub extern "system" fn Java_com_veloarch_terminal_nativebridge_VeloNative_nativeZoomFont(
    _env: JNIEnv,
    _cls: JClass,
    handle: jlong,
    scale_factor: jfloat,
) -> jfloat {
    unsafe { engine_from_handle(handle) }
        .map(|e| e.zoom_font(scale_factor))
        .unwrap_or(14.0)
}

#[no_mangle]
pub extern "system" fn Java_com_veloarch_terminal_nativebridge_VeloNative_nativeSelectionStart(
    _env: JNIEnv,
    _cls: JClass,
    handle: jlong,
    x: jfloat,
    y: jfloat,
) {
    if let Some(eng) = unsafe { engine_from_handle(handle) } {
        eng.selection_start(x, y);
    }
}

#[no_mangle]
pub extern "system" fn Java_com_veloarch_terminal_nativebridge_VeloNative_nativeSelectionUpdate(
    _env: JNIEnv,
    _cls: JClass,
    handle: jlong,
    x: jfloat,
    y: jfloat,
) {
    if let Some(eng) = unsafe { engine_from_handle(handle) } {
        eng.selection_update(x, y);
    }
}

#[no_mangle]
pub extern "system" fn Java_com_veloarch_terminal_nativebridge_VeloNative_nativeSelectionExtractAndClear(
    mut env: JNIEnv,
    _cls: JClass,
    handle: jlong,
) -> jstring {
    let text = unsafe { engine_from_handle(handle) }
        .map(|e| e.selection_extract_and_clear())
        .unwrap_or_default();
    string_to_jstr(&mut env, &text)
}

#[no_mangle]
pub extern "system" fn Java_com_veloarch_terminal_nativebridge_VeloNative_nativeSelectionMoveStart(
    _env: JNIEnv,
    _cls: JClass,
    handle: jlong,
    x: jfloat,
    y: jfloat,
) {
    if let Some(eng) = unsafe { engine_from_handle(handle) } {
        eng.selection_move_start(x, y);
    }
}

#[no_mangle]
pub extern "system" fn Java_com_veloarch_terminal_nativebridge_VeloNative_nativeSelectionMoveEnd(
    _env: JNIEnv,
    _cls: JClass,
    handle: jlong,
    x: jfloat,
    y: jfloat,
) {
    if let Some(eng) = unsafe { engine_from_handle(handle) } {
        eng.selection_move_end(x, y);
    }
}

#[no_mangle]
pub extern "system" fn Java_com_veloarch_terminal_nativebridge_VeloNative_nativeSelectionSelectAll(
    _env: JNIEnv,
    _cls: JClass,
    handle: jlong,
) {
    if let Some(eng) = unsafe { engine_from_handle(handle) } {
        eng.selection_select_all();
    }
}

#[no_mangle]
pub extern "system" fn Java_com_veloarch_terminal_nativebridge_VeloNative_nativeSelectionClear(
    _env: JNIEnv,
    _cls: JClass,
    handle: jlong,
) {
    if let Some(eng) = unsafe { engine_from_handle(handle) } {
        eng.selection_clear();
    }
}

#[no_mangle]
pub extern "system" fn Java_com_veloarch_terminal_nativebridge_VeloNative_nativePasteText(
    mut env: JNIEnv,
    _cls: JClass,
    handle: jlong,
    text: JString,
) {
    if let Some(eng) = unsafe { engine_from_handle(handle) } {
        let s = jstr_to_string(&mut env, text);
        eng.paste_text(&s);
    }
}

#[no_mangle]
pub extern "system" fn Java_com_veloarch_terminal_nativebridge_VeloNative_nativeTapUrlAt(
    mut env: JNIEnv,
    _cls: JClass,
    handle: jlong,
    x: jfloat,
    y: jfloat,
) -> jstring {
    let url = unsafe { engine_from_handle(handle) }
        .map(|e| e.tap_url_at(x, y))
        .unwrap_or_default();
    string_to_jstr(&mut env, &url)
}

#[no_mangle]
pub extern "system" fn Java_com_veloarch_terminal_nativebridge_VeloNative_nativeReloadConfig(
    _env: JNIEnv,
    _cls: JClass,
    handle: jlong,
) {
    if let Some(eng) = unsafe { engine_from_handle(handle) } {
        eng.reload_config();
    }
}

#[no_mangle]
pub extern "system" fn Java_com_veloarch_terminal_nativebridge_VeloNative_nativeDeliverClipGet(
    mut env: JNIEnv,
    _cls: JClass,
    handle: jlong,
    req_id: jlong,
    text: JString,
) {
    if let Some(eng) = unsafe { engine_from_handle(handle) } {
        let s = if text.is_null() {
            None
        } else {
            Some(jstr_to_string(&mut env, text))
        };
        eng.deliver_clip_get(req_id as u64, s);
    }
}

#[no_mangle]
pub extern "system" fn Java_com_veloarch_terminal_nativebridge_VeloNative_nativePollEvents(
    mut env: JNIEnv,
    _cls: JClass,
    handle: jlong,
) -> jstring {
    let json = unsafe { engine_from_handle(handle) }
        .map(|e| e.poll_events_json())
        .unwrap_or_else(|| "[]".to_string());
    string_to_jstr(&mut env, &json)
}
