//! Packs the action list, with its labels and glyphs from the plugin's own files, into one JSON file.

use std::{env, fs, path::Path};

use serde_json::json;

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for file in ["assets.toml", "actions.toml", "tools/sc-icons"] {
        println!("cargo:rerun-if-changed={}", root.join(file).display());
    }
    println!("cargo:rerun-if-changed=ui");
    let read = |name: &str| -> toml::Table {
        fs::read_to_string(root.join(name))
            .unwrap_or_else(|e| panic!("{name}: {e}"))
            .parse()
            .unwrap_or_else(|e| panic!("{name}: {e}"))
    };
    let holdable: Vec<String> = read("actions.toml")["action"]
        .as_array()
        .expect("actions")
        .iter()
        .filter(|a| a.get("holdable").and_then(toml::Value::as_bool) == Some(true))
        .filter_map(|a| a["name"].as_str().map(str::to_owned))
        .collect();
    let actions: Vec<_> = read("assets.toml")["asset"]
        .as_array()
        .expect("assets")
        .iter()
        .map(|asset| {
            let text = |key: &str| asset.get(key).and_then(toml::Value::as_str);
            let flag = |key: &str| asset.get(key).and_then(toml::Value::as_bool) == Some(true);
            let name = text("action").expect("an action name");
            let icon = text("glyph")
                .and_then(|glyph| fs::read_to_string(root.join("tools/sc-icons").join(glyph)).ok())
                .map(|svg| svg[svg.find("<svg").unwrap_or(0)..].to_owned());
            json!({
                "name": name,
                "label": text("label"),
                "category": text("category"),
                "icon": icon,
                "confirm": flag("hold_to_confirm"),
                "danger": flag("danger"),
                "holdable": holdable.iter().any(|h| h == name),
            })
        })
        .collect();
    let out = Path::new(&env::var("OUT_DIR").expect("OUT_DIR")).join("actions.json");
    fs::write(out, serde_json::to_string(&actions).expect("json")).expect("write actions.json");

    if env::var("CARGO_CFG_WINDOWS").is_ok() {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("ui/icon.ico")
            .set("ProductName", "Mark Deck")
            .set("FileDescription", "Mark Deck");
        res.compile().expect("the program's icon");
    }
}
