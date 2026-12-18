//! Optional macOS comparison with a locally built KorkScript csprintast.
//! Run each parse in its own process: some upstream lexer errors abort.
use std::{
    fs::{self, OpenOptions},
    io::{self, Seek, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
    process::Command,
};
use tribes::{script::Survey, Inventory, INSTALLER};

fn check(tool: &Path, bytes: &[u8]) -> io::Result<Result<usize, String>> {
    // csprintast seeks to EOF, so stdin must be seekable. Unlink before
    // writing any game data. Never derive a filesystem path from a ZIP entry.
    let path = std::env::temp_dir().join(format!("tribes-parser-{}", std::process::id()));
    let mut input = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)?;
    fs::remove_file(path)?;
    input.write_all(bytes)?;
    input.rewind()?;
    let output = Command::new(tool).arg("/dev/stdin").stdin(input).output()?;
    if !output.status.success() || !output.stderr.is_empty() {
        return Ok(Err(format!(
            "{} {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    // The upstream tool also returns zero on these syntax errors.
    let ast = String::from_utf8_lossy(&output.stdout);
    if let Some(message) = ast
        .lines()
        .find(|s| s.starts_with("Invalid token") || s.starts_with("Error parsing"))
    {
        return Ok(Err(message.to_owned()));
    }
    Ok(Ok(ast
        .lines()
        .filter(|s| s.trim() == "isDatablock = true")
        .count()))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let tool = std::env::args_os()
        .nth(1)
        .ok_or("expected path to csprintast")?;
    let mut files = 0;
    let mut failed = 0;
    let mut matches = 0;
    let mut declarations = 0;
    let mut error = None;
    Inventory::visit_scripts(Path::new(INSTALLER), |name, bytes| {
        if error.is_some() {
            return;
        }
        files += 1;
        match check(Path::new(&tool), bytes) {
            Ok(Ok(count)) => {
                let mut survey = Survey::default();
                if let Err(e) = survey.add(name, bytes) {
                    eprintln!("{name}: {e}");
                    return;
                }
                let rust = survey.blocks.values().map(Vec::len).sum::<usize>();
                if count == rust {
                    matches += 1;
                    declarations += rust;
                } else {
                    eprintln!("{name}: Rust found {rust} datablocks, KorkScript found {count}");
                }
            }
            Ok(Err(message)) => {
                failed += 1;
                eprintln!("{name}: {message}");
            }
            Err(e) => error = Some(e),
        }
    })?;
    if let Some(e) = error {
        return Err(e.into());
    }
    println!(
        "{} of {files} files without csprintast diagnostics",
        files - failed
    );
    println!("{matches} files with matching datablock counts ({declarations} declarations)");
    if matches + failed != files {
        return Err("datablock mismatch".into());
    }
    if failed > 0 {
        return Err(format!("{failed} failed parses").into());
    }
    Ok(())
}
