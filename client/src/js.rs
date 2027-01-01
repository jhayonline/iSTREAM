//! Small helpers for talking to plain JavaScript objects (hls.js, dash.js, globals).

use js_sys::{Array, Function, Object, Reflect};
use wasm_bindgen::prelude::*;

pub fn get(obj: &JsValue, key: &str) -> JsValue {
    Reflect::get(obj, &JsValue::from_str(key)).unwrap_or(JsValue::UNDEFINED)
}

pub fn global(name: &str) -> JsValue {
    get(&js_sys::global(), name)
}

pub fn call(obj: &JsValue, method: &str, args: &[JsValue]) -> Result<JsValue, JsValue> {
    let f: Function = get(obj, method).dyn_into()?;
    let list = Array::new();
    for a in args {
        list.push(a);
    }
    Reflect::apply(&f, obj, &list)
}

pub fn construct(ctor: &JsValue, args: &[JsValue]) -> Result<JsValue, JsValue> {
    let f: &Function = ctor.dyn_ref().ok_or(JsValue::NULL)?;
    let list = Array::new();
    for a in args {
        list.push(a);
    }
    Reflect::construct(f, &list)
}

pub fn obj(pairs: &[(&str, JsValue)]) -> JsValue {
    let o = Object::new();
    for (k, v) in pairs {
        let _ = Reflect::set(&o, &JsValue::from_str(k), v);
    }
    o.into()
}

pub fn encode(s: &str) -> String {
    js_sys::encode_uri_component(s).into()
}

pub fn now_ms() -> f64 {
    js_sys::Date::now()
}

pub fn log_warn(msg: &str) {
    web_sys::console::warn_1(&JsValue::from_str(msg));
}

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

pub fn storage_get(key: &str) -> Option<String> {
    storage()?.get_item(key).ok().flatten()
}

pub fn storage_set(key: &str, value: &str) {
    if let Some(s) = storage() {
        let _ = s.set_item(key, value);
    }
}

pub fn replace_location(url: &str) {
    if let Some(w) = web_sys::window() {
        let _ = w.location().replace(url);
    }
}

pub fn set_location(url: &str) {
    if let Some(w) = web_sys::window() {
        let _ = w.location().set_href(url);
    }
}
