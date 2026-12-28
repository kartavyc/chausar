//! A little JavaScript in a closed room.
//!
//! The room is a QuickJS interpreter with only the language built in: no modules, files, network,
//! timers or way back into Chausar. What goes in is a copy of `input`; what comes out is JSON. It
//! has 64 MB of memory, a small stack and five seconds, and gets a fresh interpreter every time.

use chausar_kernel::{Code, Error, Result};
use rquickjs::{CatchResultExt, CaughtError, Context, Function, Object, Runtime};
use serde_json::Value;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MEMORY: usize = 64 * 1024 * 1024;
const STACK: usize = 512 * 1024;
const TIME: Duration = Duration::from_secs(5);
const OUTPUT: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    pub result: Value,
    /// What the code said with `console.log`, at most 100 lines.
    pub logs: Vec<String>,
}

fn wrap(code: &str) -> String {
    format!("(function (input) {{ \"use strict\";\n{code}\n}})")
}
fn room() -> Result<(Runtime, Context)> {
    let rt = Runtime::new().map_err(Error::internal)?;
    rt.set_memory_limit(MEMORY);
    rt.set_max_stack_size(STACK);
    let ctx = Context::full(&rt).map_err(Error::internal)?;
    Ok((rt, ctx))
}
fn said(e: &CaughtError) -> String {
    match e {
        CaughtError::Exception(x) => {
            let msg = x.message().unwrap_or_default();
            // Line 1 is our wrapper.
            let line = x
                .stack()
                .and_then(|s| {
                    let at = s.split("eval_script:").nth(1)?;
                    at.split(|c: char| !c.is_ascii_digit()).next()?.parse::<usize>().ok()
                })
                .filter(|l| *l > 1)
                .map(|l| format!(" (line {})", l - 1))
                .unwrap_or_default();
            format!("{msg}{line}")
        }
        CaughtError::Value(v) => {
            v.as_string().and_then(|s| s.to_string().ok()).unwrap_or_else(|| "it threw a value".into())
        }
        CaughtError::Error(e) => e.to_string(),
    }
}

/// Whether it can be read at all. The reason is for the owner.
pub fn check(code: &str) -> Result<(), String> {
    let (_rt, ctx) = room().map_err(|e| e.message)?;
    ctx.with(|c| {
        c.eval::<Function, _>(wrap(code)).catch(&c).map(|_| ()).map_err(|e| format!("{}.", said(&e)))
    })
}

/// Leaves no way to make code out of text, so nothing runs but the words that were read. The hidden
/// constructors are reached through a function's prototype, not only by name.
const SEALED: &str = r#"{
    const no = undefined;
    for (const f of [function () {}, async function () {}, function* () {}, async function* () {}])
        Object.defineProperty(Object.getPrototypeOf(f), "constructor", { value: no, writable: false, configurable: false });
    for (const name of ["eval", "Function"])
        Object.defineProperty(globalThis, name, { value: no, writable: false, configurable: false });
}"#;

/// Blocking; run it on a blocking thread.
pub fn run(code: &str, input: &Value) -> Result<Output> {
    go(code, input, false)
}

/// Run a script somebody reviewed, and nothing it could put together itself. What it logs is dropped.
/// Blocking, like `run`.
pub(crate) fn decide(code: &str, input: &Value) -> Result<Value> {
    go(code, input, true).map(|o| o.result)
}

fn go(code: &str, input: &Value, sealed: bool) -> Result<Output> {
    let (rt, ctx) = room()?;
    let end = Instant::now() + TIME;
    rt.set_interrupt_handler(Some(Box::new(move || Instant::now() > end)));
    let logs: Arc<Mutex<Vec<String>>> = Arc::default();
    let result = ctx.with(|c| -> Result<Value> {
        let sink = logs.clone();
        let log = Function::new(c.clone(), move |line: String| {
            let mut l = sink.lock().unwrap_or_else(|p| p.into_inner());
            if l.len() < 100 {
                l.push(line.chars().take(1000).collect());
            }
        })
        .map_err(Error::internal)?;
        let console = Object::new(c.clone()).map_err(Error::internal)?;
        console.set("line", log).map_err(Error::internal)?;
        c.globals().set("console", console).map_err(Error::internal)?;
        c.eval::<(), _>("{ const line = console.line; delete console.line; const say = (...a) => line(a.map(x => typeof x === 'string' ? x : JSON.stringify(x)).join(' ')); console.log = console.info = console.warn = console.error = say; }").map_err(Error::internal)?;
        if sealed {
            c.eval::<(), _>(SEALED).map_err(Error::internal)?;
        }
        let failed = |e: CaughtError| {
            if Instant::now() > end {
                return Error::new(Code::Timeout, "The code ran for too long and was stopped.")
                    .recovery("It has five seconds. Do less, or split the work with a Repeat step.");
            }
            let why = said(&e);
            if why.contains("out of memory") {
                return Error::invalid("The code used too much memory and was stopped.").recovery("It has 64 MB.");
            }
            Error::invalid("The code stopped with an error.").recovery(format!("{why}."))
        };
        let f: Function = c.eval(wrap(code)).catch(&c).map_err(failed)?;
        let arg = c.json_parse(input.to_string()).catch(&c).map_err(failed)?;
        let out: rquickjs::Value = f.call((arg,)).catch(&c).map_err(failed)?;
        if out.is_promise() {
            return Err(Error::invalid("The code returned a promise.").recovery("Return the result directly. There is nothing to wait for in here."));
        }
        let text = c.json_stringify(out).catch(&c).map_err(failed)?;
        let Some(text) = text else { return Ok(Value::Null) };
        let text = text.to_string().map_err(Error::internal)?;
        if text.len() > OUTPUT {
            return Err(Error::invalid("The code returned too much.").recovery("It can hand on up to 1 MB."));
        }
        Ok(serde_json::from_str(&text)?)
    })?;
    let logs = std::mem::take(&mut *logs.lock().unwrap_or_else(|p| p.into_inner()));
    Ok(Output { result, logs })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn it_computes() {
        let o = run(
            "console.log('n', input.n); return { twice: input.n * 2, big: input.list.map(x => x + 1) }",
            &json!({"n": 21, "list": [1, 2]}),
        )
        .unwrap();
        assert_eq!(o, Output { result: json!({"twice": 42, "big": [2, 3]}), logs: vec!["n 21".into()] });
        assert_eq!(run("", &Value::Null).unwrap().result, Value::Null);
    }
    #[test]
    fn nothing_outside_exists() {
        for name in [
            "require",
            "process",
            "fetch",
            "XMLHttpRequest",
            "WebSocket",
            "std",
            "os",
            "Deno",
            "setTimeout",
            "print",
            "load",
        ] {
            assert_eq!(
                run(&format!("return typeof {name}"), &Value::Null).unwrap().result,
                json!("undefined"),
                "{name}"
            );
        }
        assert!(run("return import('fs')", &Value::Null).is_err());
        assert!(check("import fs from 'fs'").is_err());
    }
    #[test]
    fn a_reviewed_script_cannot_make_more_code() {
        assert_eq!(decide("return { wake: input.n > 1 }", &json!({"n": 2})).unwrap(), json!({"wake": true}));
        for code in [
            "return eval('1')",
            "return (0, eval)('1')",
            "return new Function('return 1')()",
            "return (function () {}).constructor('return 1')()",
            "return (async function () {}).constructor('return 1')()",
            "return (function* () {}).constructor('return 1')()",
            "return (async function* () {}).constructor('return 1')()",
            "return (() => 1).constructor('return 1')()",
            "return Object.constructor('return 1')()",
            "globalThis.eval = 1",
            "return import('fs')",
        ] {
            assert!(decide(code, &Value::Null).is_err(), "{code}");
        }
        // A workflow's own code step keeps the language as it was.
        assert_eq!(run("return eval('1 + 1')", &Value::Null).unwrap().result, json!(2));
        assert_eq!(decide("while (true) {}", &Value::Null).unwrap_err().code, Code::Timeout);
        assert_eq!(
            decide("try { while (true) {} } catch { return 1 }", &Value::Null).unwrap_err().code,
            Code::Timeout
        );
    }
    #[test]
    fn it_is_stopped() {
        let e = run("while (true) {}", &Value::Null).unwrap_err();
        assert_eq!(e.code, Code::Timeout);
        let e =
            run("const a = []; while (true) a.push('x'.repeat(1e6) + a.length)", &Value::Null).unwrap_err();
        assert!(e.message.contains("memory"), "{e:?}");
        assert!(run("function f() { return f() + 1 } return f()", &Value::Null).is_err());
        assert!(run("return 'x'.repeat(2e6)", &Value::Null).unwrap_err().message.contains("too much"));
    }
    #[test]
    fn mistakes_name_the_line() {
        let e = run("const a = 1;\nreturn a.b.c", &Value::Null).unwrap_err();
        assert!(e.recovery.as_deref().unwrap().contains("line 2"), "{e:?}");
        assert!(check("return (").is_err());
        assert!(check("return 1").is_ok());
    }
}
