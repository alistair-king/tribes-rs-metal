//! Resolve GuiChunkedBitmapCtrl's variable using the installed client default
//! and the standalone startup switch. Do not run the launcher or networking.
use super::*;
const PREFERENCE: &str = "$pref::Shell::lastBackground";
fn select(files: &BTreeMap<String, Vec<u8>>, variable: &str) -> Result<String, String> {
    let mut defs = Definitions::default();
    defs.table_assignments(
        &String::from_utf8_lossy(&files["scripts/clientdefaults.cs"]),
        "shellDefaults",
        |key| key.eq_ignore_ascii_case(PREFERENCE),
    )?;
    let source = String::from_utf8_lossy(
        files
            .get("startup.cs")
            .ok_or("missing loose startup script")?,
    );
    let tokens = lex(&source)?;
    let start = tokens
        .windows(5)
        .position(|w| {
            w[0] == "switch"
                && w[1] == "("
                && w[2].eq_ignore_ascii_case(PREFERENCE)
                && w[3..] == [")", "{"]
        })
        .ok_or("missing shell selector")?;
    let end = start + 4 + crate::script::load::body_end(&tokens[start + 4..])?;
    let mut body = vec!["(", ")", "{"];
    body.extend_from_slice(&tokens[start..=end]);
    body.push("}");
    defs.register("selectBackground", &body);
    let mut host = Controls::default();
    let mut fields = Fields::default();
    for name in ["shellDefaults", "selectBackground"] {
        Program::load(&defs, name)?.run(&mut host, &mut fields, &[])?;
    }
    fields
        .global_value(variable)
        .ok_or("missing shell background")?
        .text()
}
pub(super) fn background(
    files: &BTreeMap<String, Vec<u8>>,
    control: &[&str],
) -> Result<Vec<u8>, String> {
    let bitmap = select(files, field(control, "variable")?)?;
    let path = format!("textures/{bitmap}").to_lowercase();
    let png = files.get(&path).ok_or_else(|| format!("missing {path}"))?;
    let mut buffer = vec![0; WIDTH * HEIGHT * 4];
    if unsafe {
        crate::script::ctf::hud::panel::decode_rgba(
            png.as_ptr(),
            png.len(),
            buffer.as_mut_ptr(),
            WIDTH,
            HEIGHT,
            WIDTH * 4,
        )
    } != 1
    {
        return Err("bad shell background".into());
    }
    Ok(buffer)
}
#[test]
#[ignore = "local installer"]
fn hunters_shell_background() -> Result<(), String> {
    let mut inv = Inventory::load(Path::new(crate::INSTALLER)).map_err(|e| e.to_string())?;
    for (index, name) in [
        "Hammers",
        "BloodEagle",
        "DiamondSword",
        "Starwolf",
        "Harbingers",
        "Bioderm",
    ]
    .into_iter()
    .enumerate()
    {
        if index != 0 {
            inv.resources
                .get_mut("scripts/clientdefaults.cs")
                .unwrap()
                .extend_from_slice(format!("\n{PREFERENCE}={index};").as_bytes());
        }
        let bitmap = select(&inv.resources, "$ShellBackground")?;
        assert_eq!(bitmap, format!("gui/bg_{name}.png"));
        assert!(inv
            .resources
            .contains_key(&format!("textures/{}", bitmap.to_lowercase())));
    }
    Ok(())
}
