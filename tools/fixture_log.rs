use std::{fs, io, path::Path, process::exit};

pub fn append(path: &Path) -> fs::File {
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap()
}

pub fn record_request(dir: &Path, name: &str) -> ! {
    let path = dir.join(name);
    let pending = path.with_extension("pending");
    let mut file = fs::File::create_new(&pending).unwrap();
    if path.exists() {
        io::copy(&mut fs::File::open(&path).unwrap(), &mut file).unwrap();
    }
    io::copy(&mut io::stdin(), &mut file).unwrap();
    fs::rename(pending, path).unwrap();
    exit(1);
}
