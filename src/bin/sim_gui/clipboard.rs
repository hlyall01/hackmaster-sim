use eframe::egui;

#[derive(Default)]
pub(super) struct Clipboard {
    #[cfg(target_arch = "wasm32")]
    status: Option<std::rc::Rc<std::cell::RefCell<String>>>,
}

impl Clipboard {
    pub(super) fn copy_text(&mut self, ctx: &egui::Context, text: String) {
        #[cfg(not(target_arch = "wasm32"))]
        ctx.output_mut(|output| output.copied_text = text);

        #[cfg(target_arch = "wasm32")]
        {
            use wasm_bindgen::JsCast;

            // eframe 0.27 discards web copied_text unless web_sys_unstable_apis is
            // enabled, but that code is incompatible with our newer web-sys.
            // Use the stable API directly, starting the write in the click handler
            // so browsers that require a user gesture can accept it.
            let status = std::rc::Rc::new(std::cell::RefCell::new("Copying…".to_owned()));
            self.status = Some(status.clone());
            let clipboard = web_sys::window().and_then(|window| {
                js_sys::Reflect::get(&window.navigator(), &"clipboard".into())
                    .ok()?
                    .dyn_into::<web_sys::Clipboard>()
                    .ok()
            });
            let Some(clipboard) = clipboard else {
                *status.borrow_mut() =
                    "Clipboard unavailable. Open this site over HTTPS in a browser with clipboard support."
                        .into();
                return;
            };
            let write = clipboard.write_text(&text);
            let ctx = ctx.clone();
            wasm_bindgen_futures::spawn_local(async move {
                *status.borrow_mut() = match wasm_bindgen_futures::JsFuture::from(write).await {
                    Ok(_) => "Copied to clipboard".into(),
                    Err(_) => "Copy failed. Allow clipboard access and try again.".into(),
                };
                ctx.request_repaint();
            });
        }
    }

    pub(super) fn show_status(&self, _ui: &mut egui::Ui) {
        #[cfg(target_arch = "wasm32")]
        if let Some(status) = &self.status {
            _ui.label(status.borrow().as_str());
        }
    }
}
