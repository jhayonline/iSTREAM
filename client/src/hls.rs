//! Thin wrapper over the hls.js global loaded from the page shell.

use crate::js::{call, construct, get, global};
use wasm_bindgen::prelude::*;
use web_sys::HtmlVideoElement;

type Handler = Closure<dyn FnMut(JsValue, JsValue)>;

pub struct Hls {
    inner: JsValue,
    handlers: Vec<Handler>,
}

impl Hls {
    fn lib() -> JsValue {
        global("Hls")
    }

    pub fn is_supported() -> bool {
        let lib = Self::lib();
        lib.is_function()
            && call(&lib, "isSupported", &[]).ok().and_then(|v| v.as_bool()).unwrap_or(false)
    }

    pub fn version() -> String {
        get(&Self::lib(), "version").as_string().unwrap_or_else(|| "unavailable".into())
    }

    pub fn new(config: JsValue) -> Option<Self> {
        let inner = construct(&Self::lib(), &[config]).ok()?;
        Some(Self { inner, handlers: Vec::new() })
    }

    /// The underlying hls.js instance, for use inside event handlers.
    pub fn handle(&self) -> JsValue {
        self.inner.clone()
    }

    /// Subscribe to `Hls.Events[event]`.
    pub fn on(&mut self, event: &str, f: impl FnMut(JsValue, JsValue) + 'static) {
        let name = get(&get(&Self::lib(), "Events"), event);
        let handler: Handler = Closure::wrap(Box::new(f));
        let _ = call(&self.inner, "on", &[name, handler.as_ref().clone()]);
        self.handlers.push(handler);
    }

    pub fn load_source(&self, url: &str) {
        let _ = call(&self.inner, "loadSource", &[JsValue::from_str(url)]);
    }

    pub fn attach_media(&self, video: &HtmlVideoElement) {
        let _ = call(&self.inner, "attachMedia", &[video.clone().into()]);
    }

    pub fn destroy(self) {
        let _ = call(&self.inner, "destroy", &[]);
    }
}

/// `Hls.ErrorTypes[name]`.
pub fn error_type(name: &str) -> JsValue {
    get(&get(&Hls::lib(), "ErrorTypes"), name)
}

pub fn is_fatal(data: &JsValue) -> bool {
    get(data, "fatal").as_bool().unwrap_or(false)
}
