//! Since version 1.11 a server can ask that players have the same models as it
//! has. It marks their names in data blocks, and a checksum follows.
use crate::{
    first::world::{is_true, World},
    model::Model,
    network::wire::{self, Record, Value, FIRST, MARKS},
    vfs::Vfs,
    vm::{Level, Vm},
};
use crc32fast::Hasher;
use std::io;

/// The layouts with a model that can be marked, and its field.
const MARKED: [(&str, &str); 3] = [
    ("ShapeBaseData", "shapeFile"),
    ("ProjectileData", "bulletShapeName"),
    ("ExplosionData", "shapeName"),
];
/// Where the checksum is kept in a data block.
const SUM: &str = "checksum";

/// A name without its mark, and the fields of a script that it stands for.
pub(super) fn unmarked(name: &str) -> (&str, [(&'static str, bool); 2]) {
    let marks = [
        ("validateShape", name.starts_with(MARKS)),
        ("validateMaterials", name.starts_with(MARKS[1])),
    ];
    (name.strip_prefix(MARKS).unwrap_or(name), marks)
}
/// The name as a message has it.
pub(super) fn mark(world: &World, id: u32, place: (&str, &str), name: String) -> String {
    if name.is_empty() || !MARKED.contains(&place) || sum(world, id).is_none() {
        return name;
    }
    let mark = match is_true(world.text(id, "validateMaterials")) {
        true => MARKS[1],
        false => MARKS[0],
    };
    format!("{mark}{name}")
}
pub(super) fn sum(world: &World, id: u32) -> Option<u32> {
    world.text(id, SUM).parse().ok()
}

/// Before anyone gets them, find the checksums that the scripts ask for.
pub(super) fn prepare(vm: &mut Vm<World>) {
    let world = &vm.host;
    let asked = world.data_ids().filter_map(|id| {
        let is_asked = is_true(world.text(id, "validateShape")) && sum(world, id).is_none();
        let (field, end) = model(&world.class(id)).filter(|_| is_asked)?;
        let name = Some(world.text(id, field)).filter(|name| !name.is_empty())?;
        let textures = is_true(world.text(id, "validateMaterials"));
        Some((id, format!("{name}{end}"), textures))
    });
    for (id, file, textures) in asked.collect::<Vec<_>>() {
        match checksum(&vm.files, &file, textures) {
            Ok(sum) => {
                vm.host.set_native(id, SUM, sum.to_string().into());
                let text = format!("Server: Validation required for {file}");
                vm.print(Level::Info, text);
            }
            Err(e) => vm.print(Level::Warning, format!("{file}: {e}")),
        }
    }
}
/// Why this player can't stay, if a model isn't the one that the server has.
pub(in crate::first) fn mistake(vm: &mut Vm<World>, block: &Record) -> Option<String> {
    let Some(Value::Word(wanted)) = block.get(SUM) else {
        return None;
    };
    let (field, end) = model(block.class)?;
    let name = block.text(field)?;
    let file = format!("{}{end}", unmarked(name).0);
    let own = checksum(&vm.files, &file, name.starts_with(MARKS[1]));
    if own.is_ok_and(|own| own == *wanted) {
        vm.print(Level::Info, format!("Validated file: {file}"));
        return None;
    }
    Some(format!(
        "Client side model {file} or its textures do not match the server's and the server \
         requires validation of this model or textures."
    ))
}
/// The field with the model of a class, and what follows its name.
fn model(class: &str) -> Option<(&'static str, &'static str)> {
    let mut marked = MARKED.iter();
    let (layout, field) = marked.find(|row| wire::is_a(FIRST, class, row.0))?;
    // Only shots and explosions have the full names.
    let end = match *layout {
        "ShapeBaseData" => ".dts",
        _ => "",
    };
    Some((field, end))
}
/// A CRC-32 of the shape and then its textures, without the last step of
/// turning all bits around. Files that are missing don't count.
fn checksum(files: &Vfs, file: &str, textures: bool) -> io::Result<u32> {
    let shape = files.read(file)?;
    let mut sum = Hasher::new();
    sum.update(&shape);
    if textures {
        for material in Model::read(&shape)?.materials {
            if let Ok(texture) = files.read(&material.name) {
                sum.update(&texture);
            }
        }
    }
    Ok(!sum.finalize())
}
