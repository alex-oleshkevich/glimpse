use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use glimpse_compositors::contract::Error;
use kdl::{KdlDocument, KdlEntry, KdlNode, KdlValue, NodeKey};

use super::failed;

const LARGEST: u64 = 1 << 20;
const DEEPEST: usize = 9;

pub fn config_path() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join("niri/config.kdl"))
}

pub fn nodes(config: &Path) -> Result<Vec<(PathBuf, KdlNode)>, Error> {
    let mut nodes = Vec::new();
    if config.exists() {
        collect(config, DEEPEST, &mut nodes)?;
    }
    Ok(nodes)
}

fn collect(path: &Path, depth: usize, nodes: &mut Vec<(PathBuf, KdlNode)>) -> Result<(), Error> {
    let document =
        parse(&load(path)?).map_err(|error| failed(format!("{}: {error}", path.display())))?;
    let file = real(path);
    for node in document.nodes() {
        if node.name().value() != "include" {
            nodes.push((file.clone(), node.clone()));
        } else if depth > 1
            && let Some(target) = argument(node, 0).and_then(KdlValue::as_string)
        {
            let target = resolve(target, path);
            nodes.push((real(&target), node.clone()));
            collect(&target, depth - 1, nodes)?;
        }
    }
    Ok(())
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

fn resolve(target: &str, from: &Path) -> PathBuf {
    let target = Path::new(target);
    match (target.strip_prefix("~"), dirs::home_dir()) {
        (Ok(rest), Some(home)) => home.join(rest),
        _ => from.with_file_name("").join(target),
    }
}

pub fn real(path: &Path) -> PathBuf {
    match (path.canonicalize(), path.parent(), path.file_name()) {
        (Ok(path), ..) => path,
        (_, Some(dir), Some(name)) => real(dir).join(name),
        _ => path.to_owned(),
    }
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

pub fn parse(text: &str) -> Result<KdlDocument, Error> {
    text.parse().map_err(failed)
}

pub fn render(header: &str, nodes: Vec<KdlNode>) -> Result<String, Error> {
    let mut document = KdlDocument::new();
    *document.nodes_mut() = nodes;
    drop_last_comments(&mut document);
    document.fmt();
    let text = document.to_string();
    parse(&text)?;
    Ok(format!("{header}{text}"))
}

fn drop_last_comments(values: &mut KdlDocument) {
    let blocks = values.nodes_mut().iter_mut();
    for block in blocks.filter_map(|node| node.children_mut().as_mut()) {
        block.set_trailing("");
        drop_last_comments(block);
    }
}

pub fn argument(node: &KdlNode, key: impl Into<NodeKey>) -> Option<&KdlValue> {
    node.get(key).map(KdlEntry::value)
}

pub fn child<'a>(block: &'a KdlNode, name: &str) -> Option<&'a KdlNode> {
    block.children()?.get(name)
}

pub fn remove(values: &mut KdlDocument, name: &str) {
    values
        .nodes_mut()
        .retain(|node| node.name().value() != name);
}

pub fn set<const N: usize>(values: &mut KdlDocument, name: &str, entries: [KdlEntry; N]) {
    remove(values, name);
    let mut node = KdlNode::new(name);
    entries.into_iter().for_each(|entry| node.push(entry));
    values.nodes_mut().push(node);
}

#[cfg(test)]
pub mod testing {
    use super::*;

    pub fn config(files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().expect("a temporary directory");
        for (name, text) in files {
            let path = dir.path().join(name);
            fs::create_dir_all(path.parent().expect("a directory")).expect("a directory");
            let text = text.replace("$DIR", &dir.path().display().to_string());
            fs::write(path, text).expect("a file");
        }
        let config = dir.path().join("config.kdl");
        (dir, config)
    }
}
