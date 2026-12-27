use std::{env, fs, io::Write, path::Path, process::exit};

const READING: &str = r#"[
{"screen":"level0","size":"390x844-touch","file":"level0-390x844-touch.png","overflow":0,"chrome":"","squares":[],"duplicateThread":false,"boardCounts":[],"smallestControls":[],"shortcuts":[]},
{"screen":"level0","size":"1280x800","file":"level0-1280x800.png","overflow":0,"chrome":"","squares":[],"duplicateThread":false,"boardCounts":[],"smallestControls":[],"shortcuts":[]},
{"screen":"repository","size":"390x844-touch","file":"repository-390x844-touch.png","overflow":0,"chrome":"","squares":[],"duplicateThread":false,"boardCounts":[],"smallestControls":[],"shortcuts":[]},
{"screen":"repository","size":"1280x800","file":"repository-1280x800.png","overflow":0,"chrome":"","squares":[],"duplicateThread":false,"boardCounts":[],"smallestControls":[],"shortcuts":[]},
{"screen":"goal-board","size":"390x844-touch","file":"goal-board-390x844-touch.png","overflow":0,"chrome":"","squares":[],"duplicateThread":false,"boardCounts":[],"smallestControls":[],"shortcuts":[]},
{"screen":"goal-board","size":"1280x800","file":"goal-board-1280x800.png","overflow":0,"chrome":"","squares":[],"duplicateThread":false,"boardCounts":[],"smallestControls":[],"shortcuts":[]},
{"screen":"postit","size":"390x844-touch","file":"postit-390x844-touch.png","overflow":0,"chrome":"","squares":[],"duplicateThread":false,"boardCounts":[],"smallestControls":[],"shortcuts":[]},
{"screen":"postit","size":"1280x800","file":"postit-1280x800.png","overflow":0,"chrome":"","squares":[],"duplicateThread":false,"boardCounts":[],"smallestControls":[],"shortcuts":[]},
{"screen":"files","size":"390x844-touch","file":"files-390x844-touch.png","overflow":0,"chrome":"","squares":[],"duplicateThread":false,"boardCounts":[],"smallestControls":[],"shortcuts":[]},
{"screen":"files","size":"1280x800","file":"files-1280x800.png","overflow":0,"chrome":"","squares":[],"duplicateThread":false,"boardCounts":[],"smallestControls":[],"shortcuts":[]},
{"screen":"links","size":"390x844-touch","file":"links-390x844-touch.png","overflow":0,"chrome":"","squares":[],"duplicateThread":false,"boardCounts":[],"smallestControls":[],"shortcuts":[]},
{"screen":"links","size":"1280x800","file":"links-1280x800.png","overflow":0,"chrome":"","squares":[],"duplicateThread":false,"boardCounts":[],"smallestControls":[],"shortcuts":[]}
]"#;

pub(super) fn run(root: &Path, program: &str, args: &[&str]) {
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
    let mode = fs::read_to_string(root.join("output-mode")).unwrap_or_default();
    let mode = mode.as_str();
    match (program, args) {
        ("cargo", ["build", ..]) => {
            let candidate = Path::new("web/second").is_file();
            if mode == "build" || !candidate && mode == "noop" {
                println!("TOKEN=fixture_private_123");
                eprintln!("fixture build unavailable: missing web dependency");
                exit(1);
            }
            fs::create_dir_all("target/debug").unwrap();
            let binary = "target/debug/ac";
            let _ = fs::remove_file(binary);
            if candidate && mode == "launch-error" {
                return fs::write(binary, "").unwrap();
            }
            let ends = !candidate && mode == "baseline-exit"
                || candidate && mode.starts_with("candidate-exit");
            let ac = if ends {
                env::current_exe().unwrap()
            } else {
                root.join("screen-ac")
            };
            symlink(ac, binary).unwrap();
        }
        ("cargo", ["xtask", "web-bootstrap"]) => fs::write("web/packages", "").unwrap(),
        ("cargo", ["xtask", "workspace-view"]) => {
            env::set_current_dir("web").unwrap();
            fs::remove_file("packages").unwrap();
            fs::create_dir_all("dist/workspace").unwrap();
            let candidate = Path::new("second").is_file();
            if candidate && mode == "noop" {
                return;
            }
            fs::write("dist/workspace/index.html", "<head></head>").unwrap();
            if candidate && mode.starts_with("candidate-exit-") {
                fs::write("dist/workspace/exit-after-ready", "").unwrap();
            }
        }
        ("node", [driver]) => {
            assert_eq!(
                Path::new(driver),
                root.join("builtin-checkout/web/playwright.config.ts")
            );
            let place = |name: &str| std::path::PathBuf::from(env::var_os(name).unwrap());
            let (out, mark) = (place("AC_LOOK_OUTDIR"), place("AC_LOOK_COMPLETE"));
            let scratch = fs::metadata(mark.parent().unwrap()).unwrap().mode();
            fs::write(root.join("look-mode"), format!("{scratch:o}")).unwrap();
            let after = out.ends_with("after");
            let fail = |why: &str| {
                eprintln!("{why}");
                exit(1);
            };
            match mode {
                "product-observation" => {
                    fs::write(place("AC_LOOK_OBSERVATION"), "expected region missing").unwrap();
                    fail("fixture product observation");
                }
                "candidate-exit-ready" if after => fail("fixture connection refused"),
                "candidate-partial" if after => {
                    fs::write(place("AC_LOOK_MEASUREMENTS"), "[{").unwrap();
                    fail("fixture stopped before the complete mark");
                }
                "partial-after-cleanup-failure" if after => {
                    let partial = out.join("partial");
                    fs::create_dir_all(&partial).unwrap();
                    fs::write(partial.join("unfinished"), "partial browser output").unwrap();
                    fs::set_permissions(&partial, fs::Permissions::from_mode(0o500)).unwrap();
                    fail("later browser unavailable");
                }
                "unmeasured" => return fs::write(mark, "complete").unwrap(),
                "baseline-empty" | "baseline-empty-rule" if !after => {
                    return fs::write(mark, "complete").unwrap();
                }
                "idle-driver" => return,
                _ => (),
            }
            let reading = if after && mode == "baseline-empty-rule" {
                READING.replacen(r#""overflow":0"#, r#""overflow":1"#, 1)
            } else {
                READING.to_owned()
            };
            fs::write(place("AC_LOOK_MEASUREMENTS"), reading).unwrap();
            for file in fs::read_dir(root.join("photos")).unwrap().flatten() {
                fs::copy(file.path(), out.join(file.file_name())).unwrap();
            }
            if after && mode == "malformed-after" {
                return fs::write(out.join("level0-1280x800.png"), "not a PNG").unwrap();
            }
            if after && root.join("paused").exists() {
                fs::rename(root.join("paused"), root.join("ci")).unwrap();
            }
            if mode == "cleanup-failure" {
                fs::write(mark, "complete").unwrap();
                fail("fixture browser cleanup failed");
            }
        }
        _ => panic!("unexpected screen command {program} {args:?}"),
    }
}

pub(super) fn store_user(args: &[&str]) {
    use std::os::unix::fs::PermissionsExt;
    let store = std::path::PathBuf::from(env::var_os("AC_STORE_COPY").unwrap());
    let seal = || {
        let nested = store.join("nested");
        fs::create_dir(&nested).unwrap();
        fs::write(nested.join("file"), "").unwrap();
        let outside = Path::new(&env::var_os("HOME").unwrap()).join("outside");
        std::os::unix::fs::symlink(outside, nested.join("link")).unwrap();
        for folder in [&nested, &store] {
            fs::set_permissions(folder, fs::Permissions::from_mode(0o500)).unwrap();
        }
    };
    match args {
        ["hold"] => {
            seal();
            print!("r");
            std::io::stdout().flush().unwrap();
            std::io::copy(&mut std::io::stdin(), &mut std::io::sink()).unwrap();
        }
        ["nap"] => {
            print!("r");
            std::io::stdout().flush().unwrap();
            std::thread::sleep(std::time::Duration::from_secs(60));
        }
        ["linger"] => {
            while store.exists() {
                let _ = fs::write(store.join("late"), "more");
            }
        }
        ["leave", kept] => {
            let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
            let mut files: Vec<_> = fs::read_dir(&store)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .collect();
            files.sort();
            for file in files {
                let name = file.file_name().unwrap().to_str().unwrap();
                println!("{name} {:o}", mode(&file));
            }
            println!("{:o}", mode(store.ancestors().nth(2).unwrap()));
            fs::copy(store.join("journal.sqlite3"), kept).unwrap();
            std::process::Command::new(env::args().next().unwrap())
                .arg("linger")
                .spawn()
                .unwrap();
            seal();
            exit(7);
        }
        _ => panic!("unexpected store command {args:?}"),
    }
}
