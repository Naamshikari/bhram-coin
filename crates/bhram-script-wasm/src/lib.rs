//! The language in a browser. Every function takes text and returns
//! JSON; nothing is stored or sent anywhere.
#![forbid(unsafe_code)]

use bhram_core::hash::{from_hex, to_hex};
use bhram_lang::{compile, format, read_arguments, show_type, Error, TEMPLATES};
use bhram_vm::{fees, Package};
use serde_json::{json, Value};

fn error(e: &Error, source: &str) -> Value {
    json!({"ok": false, "error": {
        "line": e.pos.line, "col": e.pos.col,
        "message": e.message, "help": e.help, "text": e.show(source),
    }})
}

/// Name, hash, promises, actions with their cost and smallest fee.
/// Amounts are decimal strings of micro-BHRAM.
pub fn check_json(source: &str) -> Value {
    let c = match compile(source) {
        Ok(c) => c,
        Err(e) => return error(&e, source),
    };
    let p = &c.package;
    let load = fees::load_cost(p);
    let action = |f: &bhram_vm::Func, assets: u64| {
        let params: Vec<Value> = f
            .params
            .iter()
            .map(|q| json!({"name": q.name, "type": show_type(p, &q.ty)}))
            .collect();
        let sizes = p.sizes();
        let args = f
            .params
            .iter()
            .fold(0u64, |s, q| s.saturating_add(sizes.measure(&q.ty).bytes));
        let args = usize::try_from(args).unwrap_or(usize::MAX);
        let all = fees::run_cost(fees::notes_needed(p, f))
            .saturating_add(fees::step_cost(c.bytes.len() as u64, load, args))
            .saturating_add(fees::call_cost(p, f));
        json!({"name": f.name, "params": params, "cost": f.cost.to_string(),
            "fee": fees::run(all, assets).to_string()})
    };
    let actions: Vec<Value> = p.actions.iter().map(|a| action(a, 0)).collect();
    json!({
        "ok": true,
        "name": p.name,
        "hash": to_hex(&c.hash),
        "bytes": c.bytes.len(),
        "package": to_hex(&c.bytes),
        "publish_fee": fees::publish(c.bytes.len()).to_string(),
        "claims": p.claims,
        "can_change": p.upgrade.is_some(),
        "create": action(&p.create, fees::own_assets(p)),
        "actions": actions,
    })
}

/// Results and trace of every `test` block.
pub fn test_json(source: &str) -> Value {
    let c = match compile(source) {
        Ok(c) => c,
        Err(e) => return error(&e, source),
    };
    let tests: Vec<Value> = c
        .test()
        .into_iter()
        .map(|r| {
            let failed = r
                .failed
                .map(|(pos, why)| json!({"line": pos.line, "why": why}));
            json!({"name": r.name, "failed": failed, "trace": r.trace})
        })
        .collect();
    json!({"ok": true, "tests": tests})
}

pub fn format_json(source: &str) -> Value {
    match format(source) {
        Ok(s) => json!({"ok": true, "source": s}),
        Err(e) => error(&e, source),
    }
}

/// The bytes of a call's arguments, from a published package in hex, so
/// that no source is needed. `action` is a name or `create`; `values` is
/// a JSON list of texts.
pub fn arguments_json(package: &str, action: &str, values: &str) -> Value {
    let no = |m: String| json!({"ok": false, "error": {"message": m}});
    let p = from_hex(package, bhram_vm::MAX_PACKAGE_BYTES)
        .ok()
        .and_then(|b| Package::from_bytes(&b).ok());
    let Some(p) = p else {
        return no("this is not a package".into());
    };
    let i = p.action(action);
    let f = match i.and_then(|i| p.actions.get(usize::from(i))) {
        Some(f) => f,
        None if action == "create" => &p.create,
        None => return no(format!("no action `{action}`")),
    };
    let Ok(values) = serde_json::from_str::<Vec<String>>(values) else {
        return no("the values must be a list of texts".into());
    };
    match read_arguments(&p, &f.params, &values) {
        Ok(v) => {
            let b: Vec<u8> = v.iter().flat_map(bhram_vm::Value::to_bytes).collect();
            json!({"ok": true, "action": i, "args": to_hex(&b)})
        }
        Err(e) => json!({"ok": false, "error": {"message": e.message, "help": e.help}}),
    }
}

pub fn templates_json() -> Value {
    TEMPLATES
        .iter()
        .map(|(n, s)| json!({"name": n, "source": s}))
        .collect()
}

#[cfg(target_arch = "wasm32")]
mod exports {
    use wasm_bindgen::prelude::wasm_bindgen;

    #[wasm_bindgen]
    pub fn check(source: &str) -> String {
        super::check_json(source).to_string()
    }
    #[wasm_bindgen]
    pub fn test(source: &str) -> String {
        super::test_json(source).to_string()
    }
    #[wasm_bindgen]
    pub fn format(source: &str) -> String {
        super::format_json(source).to_string()
    }
    #[wasm_bindgen]
    pub fn encode_args(package: &str, action: &str, values: &str) -> String {
        super::arguments_json(package, action, values).to_string()
    }
    #[wasm_bindgen]
    pub fn templates() -> String {
        super::templates_json().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_json_with_the_facts() {
        for (_, s) in TEMPLATES {
            let v = check_json(s);
            assert_eq!(v["ok"], true);
            assert_eq!(v["hash"].as_str().unwrap().len(), 64);
            let t = test_json(s);
            assert!(t["tests"]
                .as_array()
                .unwrap()
                .iter()
                .all(|t| t["failed"].is_null()));
            assert_eq!(format_json(s)["source"], *s);
        }
        let safe = check_json(TEMPLATES.iter().find(|t| t.0 == "safe").unwrap().1);
        let safe = safe["package"].as_str().unwrap();
        let v = arguments_json(safe, "deposit", r#"["5.0 BHRAM"]"#);
        assert_eq!(v["args"], "404b4c0000000000");
        assert_eq!(v["action"], 0);
        for (p, a, v) in [
            ("00", "deposit", "[]"),
            (safe, "no", "[]"),
            (safe, "deposit", "[5]"),
            (safe, "deposit", "[]"),
        ] {
            assert_eq!(arguments_json(p, a, v)["ok"], false);
        }
        let v = check_json("language 1;\ncontract A { ation }");
        assert_eq!(v["error"]["line"], 2);
        assert_eq!(v["error"]["help"], "did you mean `action`?");
    }
}
