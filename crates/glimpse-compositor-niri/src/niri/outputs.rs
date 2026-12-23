use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use glimpse_compositors::contract::Error;
use glimpse_compositors::model::{Mode, OutputLayout, Transform};
use kdl::{KdlDocument, KdlEntry, KdlNode, KdlValue, NodeKey};
use serde_json::{Value, json};

use super::{WireLogical, WireOutput, failed};

pub const FILE: &str = "glimpse/outputs.kdl";
pub const UNKNOWN: &str = "Unknown";
const HEADER: &str = "// Written by Glimpse when display settings are kept.\n\n";
const LARGEST: u64 = 1 << 20;
const DEEPEST: usize = 9;

pub fn config_path() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join("niri/config.kdl"))
}

#[derive(Debug, Default)]
pub struct Blocks {
    pub included: bool,
    nodes: Vec<KdlNode>,
}

pub fn read(config: &Path) -> Result<Blocks, Error> {
    let mut blocks = Blocks::default();
    if config.exists() {
        collect(config, &config.with_file_name(FILE), DEEPEST, &mut blocks)?;
    }
    Ok(blocks)
}

pub fn load(path: &Path) -> Result<String, Error> {
    let unreadable = |error: io::Error| failed(format!("{}: {error}", path.display()));
    let mut text = String::new();
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(text),
        Err(error) => return Err(unreadable(error)),
    };
    let length = file
        .take(LARGEST + 1)
        .read_to_string(&mut text)
        .map_err(unreadable)?;
    match length as u64 > LARGEST {
        true => Err(failed(format!("{} is too large", path.display()))),
        false => Ok(text),
    }
}

fn collect(path: &Path, ours: &Path, depth: usize, blocks: &mut Blocks) -> Result<(), Error> {
    let document =
        parse(&load(path)?).map_err(|error| failed(format!("{}: {error}", path.display())))?;
    for node in document.nodes() {
        match node.name().value() {
            "output" => blocks.nodes.push(node.clone()),
            "include" if depth > 1 => {
                let Some(target) = argument(node, 0).and_then(KdlValue::as_string) else {
                    continue;
                };
                let target = resolve(target, path);
                if blocks.nodes.is_empty() && real(&target) == real(ours) {
                    blocks.included = true;
                }
                collect(&target, ours, depth - 1, blocks)?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn resolve(target: &str, from: &Path) -> PathBuf {
    let target = Path::new(target);
    match (target.strip_prefix("~"), dirs::home_dir()) {
        (Ok(rest), Some(home)) => home.join(rest),
        _ => from.with_file_name("").join(target),
    }
}

fn real(path: &Path) -> PathBuf {
    match (path.canonicalize(), path.parent(), path.file_name()) {
        (Ok(path), ..) => path,
        (_, Some(dir), Some(name)) => real(dir).join(name),
        _ => path.to_owned(),
    }
}

fn parse(text: &str) -> Result<KdlDocument, Error> {
    text.parse().map_err(failed)
}

fn argument(node: &KdlNode, key: impl Into<NodeKey>) -> Option<&KdlValue> {
    node.get(key).map(KdlEntry::value)
}

impl WireOutput {
    fn answers_to(&self, name: &str) -> bool {
        name.eq_ignore_ascii_case(&self.name)
            || self
                .identity()
                .is_some_and(|identity| name.eq_ignore_ascii_case(&identity))
    }

    fn identity(&self) -> Option<String> {
        let known = |text: &Option<String>| text.clone().filter(|text| text != UNKNOWN);
        let parts = [known(&self.make), known(&self.model), self.serial.clone()];
        parts.iter().any(Option::is_some).then(|| {
            parts
                .map(|part| part.unwrap_or_else(|| UNKNOWN.to_owned()))
                .join(" ")
        })
    }
}

impl Blocks {
    pub fn of(&self, output: &WireOutput) -> Option<&KdlNode> {
        find(&self.nodes, output)
    }
}

fn find<'a>(nodes: &'a [KdlNode], output: &WireOutput) -> Option<&'a KdlNode> {
    nodes
        .iter()
        .find(|node| name(node).is_some_and(|name| output.answers_to(name)))
}

fn name(node: &KdlNode) -> Option<&str> {
    argument(node, 0).and_then(KdlValue::as_string)
}

pub fn address(block: Option<&KdlNode>, output: &WireOutput) -> String {
    block.and_then(name).unwrap_or(&output.name).to_owned()
}

pub fn on_demand(block: &KdlNode) -> Option<bool> {
    let vrr = child(block, "variable-refresh-rate")?;
    let on_demand = argument(vrr, "on-demand").and_then(KdlValue::as_bool);
    Some(on_demand.unwrap_or_default())
}

fn child<'a>(block: &'a KdlNode, name: &str) -> Option<&'a KdlNode> {
    block.children()?.get(name)
}

pub fn kind(action: &Value) -> Option<&str> {
    action
        .as_object()
        .and_then(|action| action.keys().next())
        .map(String::as_str)
}

pub fn requests(entry: &OutputLayout) -> Vec<Value> {
    let mut requests = Vec::new();
    if entry.on != Some(false) {
        requests.extend(entry.mode.map(mode_request));
        requests.extend(entry.scale.map(scale_request));
        requests.extend(entry.position.map(position_request));
        requests.extend(entry.transform.map(transform_request));
        requests.extend(entry.vrr.map(|on| vrr_request(on, false)));
    }
    requests.extend(entry.on.map(|on| json!(if on { "On" } else { "Off" })));
    requests
}

pub fn undo_requests(
    entry: &OutputLayout,
    output: &WireOutput,
    block: Option<&KdlNode>,
) -> Vec<Value> {
    let mut requests = Vec::new();
    if output.logical.is_none() && entry.on == Some(true) {
        requests.push(json!("Off"));
    }
    let logical = output.logical.as_ref();
    if entry.on != Some(false) {
        if entry.mode.is_some() {
            requests.push(present_mode(output, block));
        }
        if entry.scale.is_some() {
            requests.push(match logical {
                Some(logical) => scale_request(logical.scale),
                None => json!({ "Scale": { "scale": "Automatic" } }),
            });
        }
        if entry.position.is_some() {
            requests.push(match logical {
                Some(logical) => position_request((logical.x, logical.y)),
                None => json!({ "Position": { "position": "Automatic" } }),
            });
        }
        if entry.transform.is_some() {
            let configured = block
                .and_then(|block| child(block, "transform"))
                .and_then(|node| argument(node, 0)?.as_string())
                .and_then(Transform::parse);
            requests.push(transform_request(configured.unwrap_or_default()));
        }
        if entry.vrr.is_some() {
            let configured = block.and_then(on_demand);
            requests.push(vrr_request(
                configured.is_some() || output.vrr_enabled,
                configured.unwrap_or_default(),
            ));
        }
    }
    if logical.is_some() && entry.on == Some(false) {
        requests.push(json!("On"));
    }
    requests
}

fn present_mode(output: &WireOutput, block: Option<&KdlNode>) -> Value {
    let Some(mode) = output.mode() else {
        return json!({ "Mode": { "mode": "Automatic" } });
    };
    if !output.is_custom_mode {
        return mode_request(mode);
    }
    block
        .and_then(|block| child(block, "modeline"))
        .and_then(modeline_request)
        .unwrap_or_else(|| json!({ "CustomMode": { "mode": wire_mode(mode) } }))
}

fn modeline_request(node: &KdlNode) -> Option<Value> {
    const FIELDS: [&str; 9] = [
        "clock",
        "hdisplay",
        "hsync_start",
        "hsync_end",
        "htotal",
        "vdisplay",
        "vsync_start",
        "vsync_end",
        "vtotal",
    ];
    let mut fields = serde_json::Map::new();
    for (at, field) in FIELDS.into_iter().enumerate() {
        let value = argument(node, at)?;
        let whole = value.as_i64().map(Value::from);
        let number = whole.or_else(|| value.as_f64().map(Value::from));
        fields.insert(field.to_owned(), number?);
    }
    let polarity = |at: usize| match argument(node, at)?.as_string()? {
        "+hsync" => Some("PHSync"),
        "-hsync" => Some("NHSync"),
        "+vsync" => Some("PVSync"),
        "-vsync" => Some("NVSync"),
        _ => None,
    };
    fields.insert("hsync_polarity".to_owned(), polarity(9)?.into());
    fields.insert("vsync_polarity".to_owned(), polarity(10)?.into());
    Some(json!({ "Modeline": fields }))
}

fn wire_mode(mode: Mode) -> Value {
    json!({
        "width": mode.width,
        "height": mode.height,
        "refresh": f64::from(mode.refresh_mhz) / 1000.0,
    })
}

fn mode_request(mode: Mode) -> Value {
    json!({ "Mode": { "mode": { "Specific": wire_mode(mode) } } })
}

fn scale_request(scale: f64) -> Value {
    json!({ "Scale": { "scale": { "Specific": scale } } })
}

fn position_request((x, y): (i32, i32)) -> Value {
    json!({ "Position": { "position": { "Specific": { "x": x, "y": y } } } })
}

fn transform_request(transform: Transform) -> Value {
    let name = transform.as_str().replace('-', "");
    let name = name[..1].to_ascii_uppercase() + &name[1..];
    json!({ "Transform": { "transform": name } })
}

fn vrr_request(on: bool, on_demand: bool) -> Value {
    json!({ "Vrr": { "vrr": { "vrr": on, "on_demand": on_demand } } })
}

pub fn transform(wire: &str) -> Option<Transform> {
    let name = wire.to_ascii_lowercase();
    match name.strip_prefix("flipped") {
        Some(turn) if !turn.is_empty() => Transform::parse(&format!("flipped-{turn}")),
        _ => Transform::parse(&name),
    }
}

pub fn merged(
    blocks: &Blocks,
    saved: &str,
    outputs: &[WireOutput],
    layout: &[OutputLayout],
) -> Result<String, Error> {
    let saved = parse(saved.strip_prefix(HEADER).unwrap_or(saved))?;
    let mut fresh = Vec::new();
    for output in outputs {
        let entry = layout.iter().find(|entry| entry.connector == output.name);
        let present = find(saved.nodes(), output).or_else(|| blocks.of(output));
        if present.is_none() && entry.is_none() && output.logical.is_none() {
            continue;
        }
        let mut block = present.cloned().unwrap_or_else(|| {
            let mut block = KdlNode::new("output");
            block.push(output.identity().unwrap_or_else(|| output.name.clone()));
            block
        });
        edit(&mut block, output, entry);
        fresh.push(block);
    }

    for node in saved.nodes() {
        let known = |block: &KdlNode| match (name(block), name(node)) {
            (Some(block), Some(node)) => block.eq_ignore_ascii_case(node),
            _ => false,
        };
        if !fresh.iter().any(known) {
            fresh.push(node.clone());
        }
    }

    let mut document = KdlDocument::new();
    *document.nodes_mut() = fresh;
    document.fmt();
    let text = document.to_string();
    parse(&text)?;
    Ok(format!("{HEADER}{text}"))
}

fn edit(block: &mut KdlNode, output: &WireOutput, entry: Option<&OutputLayout>) {
    let nothing = OutputLayout::default();
    let entry = entry.unwrap_or(&nothing);
    let logical = output.logical.as_ref();
    let values = block.ensure_children();

    let on = entry.on.or(logical.map(|_| true));
    if on.is_some() {
        remove(values, "off");
    }
    if on == Some(false) {
        values.nodes_mut().push(KdlNode::new("off"));
    }
    let mode = entry
        .mode
        .or_else(|| output.mode().filter(|_| !output.is_custom_mode));
    if let Some(mode) = mode {
        remove(values, "modeline");
        let refresh = f64::from(mode.refresh_mhz) / 1000.0;
        set(
            values,
            "mode",
            [KdlEntry::new(format!(
                "{}x{}@{refresh:.3}",
                mode.width, mode.height
            ))],
        );
    }
    if let Some(scale) = entry.scale.or(logical.map(|logical| logical.scale)) {
        set(values, "scale", [KdlEntry::new(scale)]);
    }
    let position = |logical: &WireLogical| (logical.x, logical.y);
    if let Some((x, y)) = entry.position.or(logical.map(position)) {
        let place = [("x", x), ("y", y)];
        set(
            values,
            "position",
            place.map(|(axis, at)| KdlEntry::new_prop(axis, i64::from(at))),
        );
    }
    if let Some(transform) = entry.transform {
        set(values, "transform", [KdlEntry::new(transform.as_str())]);
    }
    match entry.vrr {
        Some(true) if values.get("variable-refresh-rate").is_none() => {
            set(values, "variable-refresh-rate", []);
        }
        Some(false) => remove(values, "variable-refresh-rate"),
        _ => {}
    }
}

fn remove(values: &mut KdlDocument, name: &str) {
    values
        .nodes_mut()
        .retain(|node| node.name().value() != name);
}

fn set<const N: usize>(values: &mut KdlDocument, name: &str, entries: [KdlEntry; N]) {
    remove(values, name);
    let mut node = KdlNode::new(name);
    entries.into_iter().for_each(|entry| node.push(entry));
    values.nodes_mut().push(node);
}

pub fn write(path: &Path, text: &str) -> io::Result<()> {
    let target = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let dir = target
        .parent()
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    fs::create_dir_all(dir)?;
    if fs::metadata(&target).is_ok_and(|metadata| metadata.permissions().readonly()) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(text.as_bytes())?;
    file.as_file().sync_all()?;
    file.persist(&target).map(drop).map_err(|error| error.error)
}

#[cfg(test)]
#[path = "../../tests/unit/outputs.rs"]
mod tests;
