use std::{collections::BTreeMap, path::Path};
use tribes::{
    script::{Survey, Value},
    Inventory, INSTALLER,
};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut survey = Survey::default();
    let mut errors = 0;
    Inventory::visit_scripts(Path::new(INSTALLER), |name, bytes| {
        if let Err(err) = survey.add(name, bytes) {
            eprintln!("{name}: {err}");
            errors += 1;
        }
    })?;
    if errors > 0 {
        return Err(format!("{errors} failed scans").into());
    }
    println!(
        "Callback parser accepted {} of {} function bodies (syntax only)",
        survey.parsed_bodies,
        survey.parsed_bodies + survey.body_errors.len()
    );
    if std::env::args().any(|a| a == "--unsupported") {
        for (file, name, error) in &survey.body_errors {
            println!("{file} {name}: {error}");
        }
    }
    let mut classes = BTreeMap::new();
    let (mut fields, mut unresolved, mut inherited) = (0, 0, 0);
    for b in survey.blocks.values().flatten() {
        *classes.entry(&b.class).or_insert(0) += 1;
        inherited += usize::from(b.parent.is_some());
        fields += b.fields.len();
        unresolved += b
            .fields
            .values()
            .filter(|v| matches!(v, Value::Unresolved(_)))
            .count();
    }
    let declarations = survey.blocks.values().map(Vec::len).sum::<usize>();
    let repeated = survey.blocks.values().filter(|v| v.len() > 1).count();
    let exec_sites = survey.dependencies.values().map(Vec::len).sum::<usize>();
    let dynamic = survey
        .dependencies
        .values()
        .flatten()
        .filter(|s| *s == "<dynamic>")
        .count();
    println!("{} files, {declarations} declarations, {inherited} inherited, {repeated} repeated names, {} classes",
        survey.files, classes.len());
    println!("{fields} direct fields ({unresolved} unresolved values)");
    println!(
        "{} distinct function names, {} packages, {} globals, {} call names",
        survey.functions.len(),
        survey.packages.len(),
        survey.globals.len(),
        survey.calls.len()
    );
    println!(
        "{exec_sites} exec sites ({dynamic} dynamic) in {} files",
        survey.dependencies.len()
    );
    for (name, key) in [
        ("LightMaleHumanArmor", "jetForce"),
        ("LightFemaleHumanArmor", "runForce"),
        ("LightMaleHumanArmor", "max[DiscAmmo]"),
        ("LightMaleHumanArmor", "damageScale[$DamageType::Bullet]"),
        ("DiscProjectile", "dryVelocity"),
        ("ChaingunBullet", "dryVelocity"),
        ("BasicGrenade", "muzzleVelocity"),
        ("ChaingunImage", "stateScript[4]"),
    ] {
        println!("{name}.{key} = {:?}", survey.field(name, key)?);
    }
    if std::env::args().any(|a| a == "--details") {
        println!(
            "Classes {classes:#?}\nExec sites {:#?}",
            survey.dependencies
        );
        for (name, blocks) in &survey.blocks {
            for b in blocks {
                println!("{} {} {} parent {:?}", b.file, b.class, name, b.parent);
                for (key, value) in &b.fields {
                    if matches!(value, Value::Unresolved(_)) {
                        println!("unresolved {name}.{key}");
                    }
                }
            }
        }
        for package in &survey.packages {
            println!("package {package}");
        }
        for global in &survey.globals {
            println!("global {global}");
        }
        // A matching method name is only a hint. Object types and active
        // packages determine which implementation actually runs.
        let methods: std::collections::BTreeSet<_> = survey
            .functions
            .iter()
            .map(|name| name.rsplit("::").next().unwrap())
            .collect();
        for (name, count) in &survey.calls {
            let kind = if methods.contains(name.rsplit("::").next().unwrap()) {
                "script candidate"
            } else {
                "unmatched"
            };
            println!("call {name} {count} {kind}");
        }
        for name in &survey.functions {
            println!("function {name}");
        }
    }
    Ok(())
}
