//! RepairKit::onUse supplies the inventory change, repair amount and message.
//! The native shape keeps pending repair separate from its sustained repair rate.
use super::Combat;
use crate::script::runtime::{Fields, Native, Val};
const KIT: u32 = 1;
const PLAYER: u32 = 2;
const CLIENT: u32 = 3;

struct UseKit {
    selected: bool,
    count: u32,
    damage: f32,
    pending: f32,
    messages: Vec<Vec<Val>>,
}

impl Native for UseKit {
    fn lookup(&self, key: &str) -> Result<Val, String> {
        match key {
            "repairkit" => Ok(Val::Object(KIT)),
            _ => Err(format!("unknown repair kit name {key}")),
        }
    }
    fn call(&mut self, id: Option<u32>, method: &str, args: &[Val]) -> Result<Val, String> {
        use Val::*;
        match (id, method, args) {
            (None, "use", [Object(KIT)]) => self.selected = self.count > 0,
            (Some(PLAYER), "getdamagelevel", []) => return Ok(Num(self.damage)),
            (Some(PLAYER), "decinventory", [Object(KIT), Num(n)])
                if *n >= 0. && n.fract() == 0. =>
            {
                self.count = self
                    .count
                    .checked_sub(*n as u32)
                    .ok_or("repair kit inventory underflow")?;
                return Ok(Num(self.count as f32));
            }
            (Some(PLAYER), "applyrepair", [Num(n)]) if n.is_finite() => {
                self.pending = (self.pending + n.max(0.)).min(self.damage);
            }
            (None, "messageclient", [Object(CLIENT), ..]) => self.messages.push(args.to_vec()),
            _ => {
                return Err(format!(
                    "unsupported repair kit call {id:?} {method} {args:?}"
                ))
            }
        }
        Ok(Empty)
    }
}

impl Combat {
    pub(crate) fn use_repair_kit(&mut self) -> Result<(), String> {
        if self.status.health <= 0. {
            return Ok(());
        }
        let Some(scripts) = self.settings.hand_key.as_ref() else {
            return Ok(());
        };
        let mut fields = Fields::default();
        fields.put(PLAYER, "client", Val::Object(CLIENT));
        let mut host = UseKit {
            selected: false,
            count: self
                .stock
                .items
                .get("repairkit")
                .copied()
                .unwrap_or_default(),
            damage: (self.settings.tuning.armour.health - self.status.health).max(0.),
            pending: self.pending_repair,
            messages: vec![],
        };
        scripts
            .kit_key
            .run(&mut host, &mut fields, &[Val::Num(1.)])?;
        if !host.selected {
            return Ok(());
        }
        scripts.kit_use.run(
            &mut host,
            &mut fields,
            &[Val::Object(KIT), Val::Object(PLAYER)],
        )?;
        let eq = self
            .settings
            .equipment
            .as_ref()
            .ok_or("no repair kit HUD")?;
        let mut items = self.stock.items.clone();
        items.insert("repairkit".into(), host.count);
        let panel = eq.weapons.hand.purchase(&items)?;
        let notice = eq.client_notice(&host.messages)?;
        self.stock.items = items;
        self.inventory_panel = panel;
        self.pending_repair = host.pending;
        if !host.messages.is_empty() {
            self.pack_notice = notice
        }
        Ok(())
    }
    pub(crate) fn queue_patch(&mut self, amount: f32) {
        if amount > 0. && self.status.health > 0. {
            self.pending_repair = (self.pending_repair + amount)
                .min((self.settings.tuning.armour.health - self.status.health).max(0.));
        }
    }
    pub(super) fn advance_kit(&mut self, dt: f32) {
        if self.pending_repair <= 0. || self.status.health <= 0. {
            return;
        }
        let armour = &self.settings.tuning.armour;
        let available = self
            .pending_repair
            .min((armour.health - self.status.health).max(0.));
        let amount = available.min(armour.repair_rate * dt / crate::movement::ENERGY_INTERVAL);
        self.pending_repair = available - amount;
        self.status.health = (self.status.health + amount).min(armour.health);
    }
}
