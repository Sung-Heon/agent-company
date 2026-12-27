use super::phase::phase;
use super::process::{Result, command, run};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
};

type Uses<'a> = BTreeMap<&'a str, BTreeMap<&'a str, String>>;

fn number(bytes: &mut &[u8]) -> Result<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let (first, rest) = bytes.split_first().ok_or("The index ends early")?;
        *bytes = rest;
        value |= u64::from(first & 127) << shift;
        if *first < 128 {
            return Ok(value);
        }
    }
    Err("The index holds an oversized number".into())
}

enum Field<'a> {
    Number(u64),
    Bytes(&'a [u8]),
}

fn fields(mut bytes: &[u8]) -> Result<Vec<(u64, Field<'_>)>> {
    let mut found = Vec::new();
    while !bytes.is_empty() {
        let tag = number(&mut bytes)?;
        let value = match tag & 7 {
            0 => Field::Number(number(&mut bytes)?),
            2 => {
                let length = usize::try_from(number(&mut bytes)?)?;
                let (value, rest) = bytes
                    .split_at_checked(length)
                    .ok_or("The index ends early")?;
                bytes = rest;
                Field::Bytes(value)
            }
            kind => return Err(format!("The index holds a field of kind {kind}").into()),
        };
        found.push((tag >> 3, value));
    }
    Ok(found)
}

struct Place<'a> {
    file: &'a str,
    line: u64,
    name: &'a str,
    defines: bool,
}

fn places(index: &[u8]) -> Result<Vec<Place<'_>>> {
    let mut places = Vec::new();
    for (tag, document) in fields(index)? {
        let (2, Field::Bytes(document)) = (tag, document) else {
            continue;
        };
        let document = fields(document)?;
        let path = document.iter().find_map(|field| match field {
            (1, Field::Bytes(path)) => Some(*path),
            _ => None,
        });
        let file = std::str::from_utf8(path.ok_or("A file in the index has no path")?)?;
        for occurrence in document {
            let (2, Field::Bytes(occurrence)) = occurrence else {
                continue;
            };
            let (mut line, mut name, mut roles) = (0, "", 0);
            for field in fields(occurrence)? {
                match field {
                    (1, Field::Bytes(mut range)) => line = number(&mut range)? + 1,
                    (2, Field::Bytes(symbol)) => name = std::str::from_utf8(symbol)?,
                    (3, Field::Number(set)) => roles = set,
                    _ => (),
                }
            }
            let (module, local) = (name.ends_with('/'), name.starts_with("local "));
            if !module && !local {
                let defines = roles & 1 == 1;
                places.push(Place {
                    file,
                    line,
                    name,
                    defines,
                });
            }
        }
    }
    Ok(places)
}

fn uses<'a>(places: &[Place<'a>]) -> Uses<'a> {
    let mut homes = BTreeMap::new();
    for place in places.iter().filter(|place| place.defines) {
        homes.entry(place.name).or_insert(place);
    }
    let mut uses = Uses::new();
    for place in places.iter().filter(|place| !place.defines) {
        if let Some(home) = homes.get(place.name)
            && home.file != place.file
        {
            let item = place.name.rsplit(' ').next().unwrap_or(place.name);
            uses.entry(place.file)
                .or_default()
                .entry(home.file)
                .or_insert_with(|| {
                    format!(
                        "{}:{} uses {item} of {}:{}",
                        place.file, place.line, home.file, home.line
                    )
                });
        }
    }
    uses
}

fn reach<'a>(uses: &Uses<'a>, from: &'a str) -> BTreeSet<&'a str> {
    let (mut seen, mut next) = (BTreeSet::new(), vec![from]);
    while let Some(file) = next.pop() {
        for file in uses.get(file).into_iter().flat_map(BTreeMap::keys) {
            if seen.insert(*file) {
                next.push(file);
            }
        }
    }
    seen
}

fn cycles(uses: &Uses) -> Vec<String> {
    let reached: BTreeMap<_, _> = uses.keys().map(|file| (*file, reach(uses, file))).collect();
    let mutual = |a: &str, b: &str| {
        let sees = |from, to| {
            reached
                .get(from)
                .is_some_and(|files: &BTreeSet<_>| files.contains(to))
        };
        sees(a, b) && sees(b, a)
    };
    uses.iter()
        .flat_map(|(file, homes)| homes.iter().filter(|(home, _)| mutual(file, home)))
        .map(|(_, use_)| use_.clone())
        .collect()
}

fn found(root: &str) -> Result<Vec<String>> {
    let dir = tempfile::tempdir()?;
    let (index, config) = (dir.path().join("index"), dir.path().join("config"));
    fs::write(&config, r#"{"cfg":{"setTest":false}}"#)?;
    run(command("rust-analyzer")
        .args(["scip", root, "--output"])
        .arg(&index)
        .arg("--config-path")
        .arg(&config)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null()))?;
    let index = fs::read(&index)?;
    let places = places(&index)?;
    let raw = |at: &&Place| at.name.contains(" fs/impl#[File]") && at.name.contains("lock");
    let own = |at: &&Place| !at.file.starts_with("crates/") || at.file.ends_with("/file_lock.rs");
    if let Some(at) = places.iter().filter(raw).find(|at| !own(at)) {
        return Err(format!("{}:{} must lock through FileLock", at.file, at.line).into());
    }
    let uses = uses(&places);
    if uses.is_empty() {
        return Err(format!("The analyzer found no use between the files of {root}").into());
    }
    Ok(cycles(&uses))
}

pub(super) fn check() -> Result {
    phase("File cycles", none)
}

fn none() -> Result {
    let found = std::thread::scope(|scope| {
        let tools = scope.spawn(|| found("tools"));
        let product = found(".");
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(
            [product?, tools.join().expect("Tools index")?].concat(),
        )
    })?;
    for use_ in &found {
        eprintln!("{use_}");
    }
    match found.len() {
        0 => Ok(()),
        count => Err(format!("{count} uses close a loop between files").into()),
    }
}
