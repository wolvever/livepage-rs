use anyhow::{Context as _, Result, anyhow};
use base64::{Engine, engine::general_purpose::STANDARD};
use rquickjs::{
    CatchResultExt, Context, Function, Module, Object, Runtime, loader::bundle::Bundle,
};
use serde_json::{Value, json};

const CODE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/sfc.bin"));
pub fn available() -> bool {
    !CODE.is_empty()
}

// Vue reads the HTML entity table via the browser's atob function. The JS
// Buffer fallback otherwise dominates startup in a fresh context.
fn atob(input: String) -> rquickjs::Result<String> {
    STANDARD
        .decode(input)
        .map(|bytes| bytes.into_iter().map(char::from).collect())
        .map_err(|_| rquickjs::Error::new_from_js("base64", "binary string"))
}

#[derive(Default)]
pub struct Compiler(Option<Context>);

impl Compiler {
    pub fn compile(&mut self, job: &Value) -> Result<String> {
        let path = job["vue"].as_str().context("missing Vue path")?;
        let text = job["source"].as_str().context("missing Vue source")?;
        if self.0.is_none() {
            let rt = Runtime::new()?;
            let bundle = Bundle(&[("sfc", CODE)][..]);
            rt.set_loader(bundle, bundle);
            let context = Context::full(&rt)?;
            context.with(|ctx| {
                ctx.globals()
                    .set("atob", Function::new(ctx.clone(), atob)?)?;
                Module::import(&ctx, "sfc")
                    .and_then(|p| p.finish::<Object>())
                    .and_then(|m| {
                        ctx.globals()
                            .set("compileVue", m.get::<_, Function>("compileVue")?)
                    })
                    .catch(&ctx)
                    .map_err(|e| anyhow!("loading Vue compiler: {e}"))
            })?;
            self.0 = Some(context);
        }
        self.0
            .as_ref()
            .context("Vue compiler unavailable")?
            .with(|ctx| {
                let compile: Function = ctx.globals().get("compileVue")?;
                let out: Object = compile
                    .call((path, text))
                    .catch(&ctx)
                    .map_err(|e| anyhow!("{path}: {e}"))?;
                Ok(
                    json!({"code":out.get::<_,String>("code")?,"css":out.get::<_,String>("css")?})
                        .to_string(),
                )
            })
    }
}
