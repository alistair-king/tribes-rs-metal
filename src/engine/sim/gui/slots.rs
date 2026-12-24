//! The rows of weapons and items on the play HUD.
use super::{
    super::{
        methods::{this, Row},
        Sim,
    },
    layout::int,
    look::Color,
    paint::{Area, Painter},
};
use crate::engine::vm::{Value, Vm};
use std::{collections::BTreeMap, rc::Rc};

#[derive(Default)]
pub(super) struct Slots {
    /// In the order on screen, each with its amount. Below 0 is without end.
    items: Vec<(i32, i32)>,
    /// Pictures by slot. The first one a slot gets stays.
    pictures: BTreeMap<i32, Rc<str>>,
    background: Rc<str>,
    highlight: Rc<str>,
    endless: Rc<str>,
    active: i32,
    /// One slot, as wide and high as the largest picture.
    size: [i32; 2],
    /// Where that picture starts.
    shift: [i32; 2],
}
/// The original has no more slots than this.
const MOST: usize = 32;
/// The targeting laser stays at the end of the weapons.
const LAST: i32 = 9;
const AMOUNT_COLOR: [f32; 3] = [0.631, 0.827, 0.996];

impl Slots {
    fn add(&mut self, slot: i32, amount: i32) -> bool {
        if slot >= self.pictures.len() as i32 || self.items.iter().any(|(s, _)| *s == slot) {
            return false;
        }
        let end = self.items.len();
        let last = self.items.last().is_some_and(|(slot, _)| *slot == LAST);
        self.items.insert(end - usize::from(last), (slot, amount));
        true
    }
    fn remove(&mut self, slot: i32) {
        self.items.retain(|(other, _)| *other != slot);
        if self.active == slot {
            self.active = -1;
        }
    }
}

impl Vm<Sim> {
    fn slots(&mut self, id: u32) -> &mut Slots {
        self.host.screen.slots.entry(id).or_insert_with(|| Slots {
            active: -1,
            ..Slots::default()
        })
    }
    /// Make room for a picture.
    fn cover(&mut self, id: u32, name: &str, offset: &str) {
        let size = self.image(name).map_or([0; 2], |image| image.size);
        let offset: [i32; 2] = self.host.ints(id, offset);
        let slots = self.slots(id);
        for i in 0..2 {
            if size[i] + offset[i] > slots.size[i] + slots.shift[i] {
                slots.size[i] = size[i];
                slots.shift[i] = offset[i];
            }
        }
    }
    /// Weapons are below each other, everything else side by side.
    fn is_column(&self, id: u32) -> bool {
        self.host.is_a(id, "HudWeapons")
    }
    fn add_slot(&mut self, id: u32, slot: &str, amount: &str) {
        if !self.slots(id).add(int(slot), int(amount)) {
            return;
        }
        let [space] = self.host.ints(id, "backGroundSpace");
        let axis = usize::from(self.is_column(id));
        let slots = self.slots(id);
        let mut size = slots.size;
        size[axis] = (size[axis] + space) * slots.items.len() as i32;
        let size = std::array::from_fn(|i| size[i] + slots.shift[i]);
        self.resize(id, self.host.rect(id).at, size);
    }
}

pub(super) fn paint(p: &mut Painter, vm: &mut Vm<Sim>, area: &Area) {
    let id = area.id;
    let Some(slots) = vm.host.screen.slots.remove(&id) else {
        return;
    };
    let alpha = super::hud::opacity(vm, id);
    let white = [255, 255, 255, alpha];
    let [r, g, b] = AMOUNT_COLOR.map(|n| (n * 255.) as u8);
    let offsets = ["backGroundOffset", "iconOffset", "ammoOffset"];
    let [back, icon, amount_at] = offsets.map(|name| vm.host.ints::<2>(id, name));
    let [space] = vm.host.ints(id, "backGroundSpace");
    let axis = usize::from(vm.is_column(id));
    let mut at = area.rect.at;
    let draw = |p: &mut Painter, vm: &mut Vm<Sim>, name: &str, at: [i32; 2], by: [i32; 2]| {
        let image = vm.image(name)?;
        p.image(&image, [at[0] + by[0], at[1] + by[1]], white);
        Some(image.size)
    };
    for (slot, amount) in &slots.items {
        let Some(picture) = slots.pictures.get(slot) else {
            continue;
        };
        let size = draw(p, vm, &slots.background, at, back);
        draw(p, vm, picture, at, icon);
        if *slot == slots.active {
            draw(p, vm, &slots.highlight, at, [0; 2]);
        }
        if let (true, Some(font)) = (*amount >= 0, area.look.font.clone()) {
            let text = amount.to_string();
            // Room for three digits, with shorter numbers in the middle.
            let part = match text.len() {
                1 => 1.,
                digits => 3. / digits as f32 - 1.,
            };
            let left = (font.width("0") as f32 * part) as i32;
            let place = [at[0] + amount_at[0] + left, at[1] + amount_at[1]];
            let color: Color = [r, g, b, alpha];
            p.text(&font, place, &text, color, &[]);
        } else {
            draw(p, vm, &slots.endless, at, amount_at);
        }
        at[axis] += size.unwrap_or_default()[axis] + space;
    }
    vm.host.screen.slots.insert(id, slots);
}

fn add(vm: &mut Vm<Sim>, a: &[Rc<str>]) -> Value {
    vm.add_slot(this(a), &a[1], &a[2]);
    ().into()
}
fn remove(vm: &mut Vm<Sim>, a: &[Rc<str>]) -> Value {
    vm.slots(this(a)).remove(int(&a[1]));
    ().into()
}
fn activate(vm: &mut Vm<Sim>, a: &[Rc<str>]) -> Value {
    let slot = int(&a[1]);
    let slots = vm.slots(this(a));
    let has = slots.items.iter().any(|(other, _)| *other == slot);
    slots.active = if has { slot } else { -1 };
    ().into()
}
fn amount(vm: &mut Vm<Sim>, a: &[Rc<str>]) -> Value {
    let mut items = vm.slots(this(a)).items.iter_mut();
    if let Some((_, amount)) = items.find(|(slot, _)| *slot == int(&a[1])) {
        *amount = int(&a[2]);
    }
    ().into()
}
fn picture(vm: &mut Vm<Sim>, a: &[Rc<str>]) -> Value {
    let slots = vm.slots(this(a));
    if !a[2].is_empty() && slots.pictures.len() < MOST {
        slots.pictures.entry(int(&a[1])).or_insert(a[2].clone());
        vm.cover(this(a), &a[2], "iconOffset");
    }
    ().into()
}
fn background(vm: &mut Vm<Sim>, a: &[Rc<str>]) -> Value {
    vm.slots(this(a)).background = a[1].clone();
    vm.cover(this(a), &a[1], "backGroundOffset");
    ().into()
}
fn highlight(vm: &mut Vm<Sim>, a: &[Rc<str>]) -> Value {
    vm.slots(this(a)).highlight = a[1].clone();
    vm.cover(this(a), &a[1], "highLightOffset");
    ().into()
}
fn endless(vm: &mut Vm<Sim>, a: &[Rc<str>]) -> Value {
    vm.slots(this(a)).endless = a[1].clone();
    vm.cover(this(a), &a[1], "iconOffset");
    ().into()
}
fn clear(vm: &mut Vm<Sim>, a: &[Rc<str>]) -> Value {
    let slots = vm.slots(this(a));
    slots.items.clear();
    slots.active = -1;
    ().into()
}

pub(super) const CALLS: &[Row] = &[
    ("HudWeapons", "addWeapon", add),
    ("HudWeapons", "removeWeapon", remove),
    ("HudWeapons", "setActiveWeapon", activate),
    ("HudWeapons", "setAmmo", amount),
    ("HudWeapons", "setWeaponBitmap", picture),
    ("HudWeapons", "setBackGroundBitmap", background),
    ("HudWeapons", "setHighLightBitmap", highlight),
    ("HudWeapons", "setInfiniteAmmoBitmap", endless),
    ("HudWeapons", "clearAll", clear),
    ("HudInventory", "addInventory", add),
    ("HudInventory", "removeInventory", remove),
    ("HudInventory", "setActiveInventory", activate),
    ("HudInventory", "setAmount", amount),
    ("HudInventory", "setInventoryBitmap", picture),
    ("HudInventory", "setBackGroundBitmap", background),
    ("HudInventory", "setHighLightBitmap", highlight),
    ("HudInventory", "setInfiniteAmountBitmap", endless),
    ("HudInventory", "clearAll", clear),
    ("HudVehicleWeapon", "addWeapon", add),
    ("HudVehicleWeapon", "removeWeapon", remove),
    ("HudVehicleWeapon", "setActiveWeapon", activate),
    ("HudVehicleWeapon", "setAmount", amount),
    ("HudVehicleWeapon", "setWeaponBitmap", picture),
    ("HudVehicleWeapon", "setBackGroundBitmap", background),
    ("HudVehicleWeapon", "setHighLightBitmap", highlight),
    ("HudVehicleWeapon", "setInfiniteAmountBitmap", endless),
    ("HudVehicleWeapon", "clearAll", clear),
    ("HudWeaponInvBase", "getActiveItem", |vm, a| {
        vm.slots(this(a)).active.into()
    }),
    ("HudWeaponInvBase", "getNumItems", |vm, a| {
        (vm.slots(this(a)).pictures.len() as u32).into()
    }),
    ("HudWeaponInvBase", "getNumSlots", |vm, a| {
        (vm.slots(this(a)).items.len() as u32).into()
    }),
    ("HudWeaponInvBase", "getSlotId", |vm, a| {
        let item = vm.slots(this(a)).items.get(int(&a[1]) as usize).copied();
        item.map_or(-1, |(slot, _)| slot).into()
    }),
    ("HudWeaponInvBase", "getSlotCount", |vm, a| {
        let item = vm.slots(this(a)).items.get(int(&a[1]) as usize).copied();
        item.map_or(-1, |(_, amount)| amount).into()
    }),
    ("HudWeaponInvBase", "getItemBitmap", |vm, a| {
        let picture = vm.slots(this(a)).pictures.get(&int(&a[1])).cloned();
        picture.unwrap_or_default().into()
    }),
    ("HudWeaponInvBase", "getBackgroundBitmap", |vm, a| {
        vm.slots(this(a)).background.clone().into()
    }),
    ("HudWeaponInvBase", "getHighLightBitmap", |vm, a| {
        vm.slots(this(a)).highlight.clone().into()
    }),
    ("HudWeaponInvBase", "getInfiniteBitmap", |vm, a| {
        vm.slots(this(a)).endless.clone().into()
    }),
    ("HudWeaponInvBase", "reset", |vm, a| {
        let slots = vm.slots(this(a));
        slots.items.clear();
        slots.pictures.clear();
        slots.active = -1;
        ().into()
    }),
];
