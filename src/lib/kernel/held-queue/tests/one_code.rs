//! That what is proved is what is built: the prover's own `cfg` chooses the
//! proof and the lint for it, and nothing else.
#![allow(
    clippy::expect_used,
    clippy::missing_docs_in_private_items,
    clippy::disallowed_methods,
    reason = "test code"
)]

use ferrix_held_queue as _;
use ferrix_sync as _;
use ferrix_virtqueue as _;

use std::fs;
use std::path::Path;

/// The lines that may name it, each with the line it stands over.
const ALLOWED: [(&str, &str); 3] = [
    ("#![cfg_attr(not(kani), forbid(unsafe_code))]", ""),
    ("#![cfg_attr(kani, deny(unsafe_code))]", ""),
    ("#[cfg(kani)]", "mod proof;"),
];

/// The lines of `text` that name the prover and are not [`ALLOWED`].
fn strays(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let mut found = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        let code = line.split("//").next().unwrap_or_default();
        let next = lines.get(at + 1).copied().unwrap_or_default();
        let named = code
            .split(|letter: char| !letter.is_alphanumeric() && letter != '_')
            .any(|word| word == "kani");
        let allowed = ALLOWED
            .iter()
            .any(|(whole, over)| line == whole && (over.is_empty() || next == *over));
        if named && !allowed {
            found.push((*line).to_owned());
        }
    }
    found
}

fn look(directory: &Path, looked: &mut usize, found: &mut Vec<String>) {
    for entry in fs::read_dir(directory).expect("a directory") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            look(&path, looked, found);
        } else if path.extension().is_some_and(|end| end == "rs") && !path.ends_with("src/proof.rs")
        {
            *looked += 1;
            let text = fs::read_to_string(&path).expect("a source file");
            found.extend(
                strays(&text)
                    .into_iter()
                    .map(|line| format!("{}: {line}", path.display())),
            );
        }
    }
}

#[test]
fn the_prover_is_given_no_other_code() {
    let (mut looked, mut found) = (0, Vec::new());
    look(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut looked,
        &mut found,
    );
    assert!(looked >= 4, "only {looked} files looked at");
    assert_eq!(found, Vec::<String>::new());
}

/// The control: each way a second code could be given to it is seen.
#[test]
fn a_stray_is_seen() {
    for planted in [
        "    if cfg!(kani) { 4 } else { 8 }",
        "#[cfg(not(kani))]\nfn check() {}",
        "#[cfg(kani)]\nfn check() {}",
        "#[cfg(any(test, kani))]\nmod proof;",
        "#[cfg_attr(kani, path = \"other.rs\")]\nmod slots;",
        "#[kani::stub(a, b)]",
    ] {
        assert_eq!(strays(planted).len(), 1, "{planted}");
    }
    assert!(strays("#[cfg(kani)]\nmod proof;\n// kani is the prover").is_empty());
}
