use std::collections::{BTreeMap, BTreeSet};

use bevy_ecs::prelude::Resource;
use hoc_data::map::WorldMapData;
use hoc_data::templates::{BattalionKind, SupportKind, TemplatesConfig};
use serde::{Deserialize, Serialize};

/// Editable 3x3 battalion + 3 support company division template owned by a country.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DivisionTemplate {
    pub id: String,
    pub owner_tag: String,
    pub name: String,
    pub short_code: String,
    pub battalions: [Option<BattalionKind>; 9],
    pub support: [Option<SupportKind>; 3],
}

/// Deterministic aggregated combat, mobility, upkeep, and production stats for a template.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ComputedTemplateStats {
    pub soft_attack: u32,
    pub hard_attack: u32,
    pub defense: u32,
    pub armor_weight_pct: u32,
    pub speed_kph: u32,
    pub cost_ic_days: u32,
    pub manpower_k: u32,
    pub supply_per_day_tenths: u32,
    pub oil_per_day_tenths: u32,
    pub max_org: u32,
    pub speed_pct_bonus: u16,
    pub entrench_defense_bonus: u8,
}

/// Per-nation Army XP and editable division templates (Stage 9).
#[derive(Debug, Clone, PartialEq, Eq, Default, Resource, Serialize, Deserialize)]
pub struct TemplateState {
    pub config: Option<TemplatesConfig>,
    pub army_xp: BTreeMap<String, u32>,
    pub templates: BTreeMap<String, Vec<DivisionTemplate>>,
    pub next_custom_seq: u64,
}

impl TemplateState {
    pub fn initialize_from_map(map: &WorldMapData, config: &TemplatesConfig) -> Self {
        let mut army_xp = BTreeMap::new();
        let mut templates = BTreeMap::new();
        for c in &map.countries {
            army_xp.insert(c.tag.clone(), if c.is_major { 15 } else { 10 });
            templates.insert(c.tag.clone(), starter_templates(&c.tag));
        }
        Self {
            config: Some(config.clone()),
            army_xp,
            templates,
            next_custom_seq: 1,
        }
    }

    pub fn xp_for(&self, tag: &str) -> u32 {
        self.army_xp.get(tag).copied().unwrap_or(0)
    }

    pub fn grant_army_xp(&mut self, tags: &BTreeSet<String>, amount: u32) {
        if amount == 0 {
            return;
        }
        for tag in tags {
            let entry = self.army_xp.entry(tag.clone()).or_insert(0);
            *entry = (*entry).saturating_add(amount).min(500);
        }
    }

    pub fn find_template(&self, tag: &str, template_id: &str) -> Option<&DivisionTemplate> {
        self.templates
            .get(tag)?
            .iter()
            .find(|t| t.id == template_id)
    }

    pub fn compute_stats(&self, tmpl: &DivisionTemplate) -> ComputedTemplateStats {
        let Some(cfg) = &self.config else {
            return ComputedTemplateStats::default();
        };
        let mut soft = 0u32;
        let mut hard = 0u32;
        let mut def = 0u32;
        let mut armor_sum = 0u32;
        let mut bat_count = 0u32;
        let mut min_speed = u32::MAX;
        let mut cost = 0u32;
        let mut mp = 0u32;
        let mut sup = 0u32;
        let mut oil = 0u32;
        let mut org_bonus = 0i32;
        let mut spd_pct = 0i32;
        let mut sup_save_pct = 0u32;
        let mut entr_bonus = 0u8;

        for kind in tmpl.battalions.into_iter().flatten() {
            if let Some(s) = cfg.battalions.get(&kind) {
                soft += s.soft_attack;
                hard += s.hard_attack;
                def += s.defense;
                armor_sum += s.armor_weight;
                bat_count += 1;
                min_speed = min_speed.min(s.speed_kph.max(1));
                cost += s.cost_ic_days;
                mp += s.manpower_k;
                sup += s.supply_tenths;
                oil += s.oil_tenths;
                org_bonus += i32::from(s.org_bonus);
            }
        }
        for kind in tmpl.support.into_iter().flatten() {
            if let Some(s) = cfg.support.get(&kind) {
                soft += s.soft_attack;
                hard += s.hard_attack;
                def += s.defense;
                cost += s.cost_ic_days;
                mp += s.manpower_k;
                sup += s.supply_tenths;
                oil += s.oil_tenths;
                org_bonus += i32::from(s.org_bonus);
                spd_pct += i32::from(s.speed_pct_bonus);
                sup_save_pct = sup_save_pct.saturating_add(u32::from(s.supply_save_pct));
                entr_bonus = entr_bonus.saturating_add(s.entrench_defense_bonus);
            }
        }

        let sup_mult = 100u32.saturating_sub(sup_save_pct.min(40));
        let eff_sup = (sup * sup_mult).div_ceil(100);
        let armor_pct = armor_sum.checked_div(bat_count).unwrap_or(0).min(100);
        let speed_kph = if min_speed == u32::MAX { 4 } else { min_speed };
        let max_org = (32i32 + org_bonus).clamp(20, 75) as u32;

        ComputedTemplateStats {
            soft_attack: soft.max(4),
            hard_attack: hard,
            defense: def.max(4),
            armor_weight_pct: armor_pct,
            speed_kph,
            cost_ic_days: cost.max(100),
            manpower_k: mp.max(2),
            supply_per_day_tenths: eff_sup.max(2),
            oil_per_day_tenths: oil,
            max_org,
            speed_pct_bonus: spd_pct.max(0) as u16,
            entrench_defense_bonus: entr_bonus,
        }
    }

    pub fn effective_stats_for(&self, tag: &str, unit_type: &str) -> Option<ComputedTemplateStats> {
        let tmpl = self.find_template(tag, unit_type)?;
        Some(self.compute_stats(tmpl))
    }

    /// Modifies a battalion cell (`0..9`) in the 3x3 grid, spending Army XP.
    pub fn set_battalion(
        &mut self,
        tag: &str,
        template_id: &str,
        slot: usize,
        kind: Option<BattalionKind>,
    ) -> Result<(), &'static str> {
        if slot >= 9 {
            return Err("invalid battalion slot");
        }
        let cost = self
            .config
            .as_ref()
            .map(|c| c.battalion_edit_xp_cost)
            .unwrap_or(5);
        if self.xp_for(tag) < cost {
            return Err("insufficient Army XP");
        }
        let Some(list) = self.templates.get_mut(tag) else {
            return Err("unknown country");
        };
        let Some(tmpl) = list.iter_mut().find(|t| t.id == template_id) else {
            return Err("unknown template");
        };
        if tmpl.battalions[slot] == kind {
            return Ok(());
        }
        let prev = tmpl.battalions[slot];
        tmpl.battalions[slot] = kind;
        if tmpl.battalions.iter().all(Option::is_none) {
            tmpl.battalions[slot] = prev;
            return Err("template must keep at least 1 battalion");
        }
        *self.army_xp.entry(tag.to_string()).or_insert(0) -= cost;
        Ok(())
    }

    /// Modifies a support company slot (`0..3`), spending Army XP.
    pub fn set_support(
        &mut self,
        tag: &str,
        template_id: &str,
        slot: usize,
        kind: Option<SupportKind>,
    ) -> Result<(), &'static str> {
        if slot >= 3 {
            return Err("invalid support slot");
        }
        let cost = self
            .config
            .as_ref()
            .map(|c| c.support_edit_xp_cost)
            .unwrap_or(5);
        if self.xp_for(tag) < cost {
            return Err("insufficient Army XP");
        }
        let Some(list) = self.templates.get_mut(tag) else {
            return Err("unknown country");
        };
        let Some(tmpl) = list.iter_mut().find(|t| t.id == template_id) else {
            return Err("unknown template");
        };
        if tmpl.support[slot] == kind {
            return Ok(());
        }
        if let Some(k) = kind
            && tmpl
                .support
                .iter()
                .enumerate()
                .any(|(i, s)| i != slot && *s == Some(k))
        {
            return Err("duplicate support company");
        }
        tmpl.support[slot] = kind;
        *self.army_xp.entry(tag.to_string()).or_insert(0) -= cost;
        Ok(())
    }

    /// Creates a new blank-ish custom infantry template for `tag`, spending Army XP.
    pub fn create_custom_template(
        &mut self,
        tag: &str,
        name: String,
    ) -> Result<String, &'static str> {
        let cost = self
            .config
            .as_ref()
            .map(|c| c.new_template_xp_cost)
            .unwrap_or(10);
        if self.xp_for(tag) < cost {
            return Err("insufficient Army XP");
        }
        let seq = self.next_custom_seq.max(1);
        self.next_custom_seq = seq.saturating_add(1);
        let id = format!("custom_{seq}");
        let mut battalions = [None; 9];
        battalions[0] = Some(BattalionKind::Infantry);
        battalions[3] = Some(BattalionKind::Infantry);
        battalions[6] = Some(BattalionKind::Infantry);
        self.templates
            .entry(tag.to_string())
            .or_default()
            .push(DivisionTemplate {
                id: id.clone(),
                owner_tag: tag.to_string(),
                name,
                short_code: "CUS".to_string(),
                battalions,
                support: [None; 3],
            });
        *self.army_xp.entry(tag.to_string()).or_insert(0) -= cost;
        Ok(id)
    }
}

fn starter_templates(tag: &str) -> Vec<DivisionTemplate> {
    let mut inf_bats = [None; 9];
    inf_bats[0] = Some(BattalionKind::Infantry);
    inf_bats[1] = Some(BattalionKind::Infantry);
    inf_bats[3] = Some(BattalionKind::Infantry);
    inf_bats[4] = Some(BattalionKind::Infantry);

    let mut mot_bats = [None; 9];
    mot_bats[0] = Some(BattalionKind::Motorized);
    mot_bats[1] = Some(BattalionKind::Motorized);
    mot_bats[3] = Some(BattalionKind::Motorized);

    let mut arm_bats = [None; 9];
    arm_bats[0] = Some(BattalionKind::LightArmor);
    arm_bats[1] = Some(BattalionKind::MediumArmor);
    arm_bats[3] = Some(BattalionKind::Motorized);

    vec![
        DivisionTemplate {
            id: "infantry_div".to_string(),
            owner_tag: tag.to_string(),
            name: "Infantry Division".to_string(),
            short_code: "INF".to_string(),
            battalions: inf_bats,
            support: [Some(SupportKind::Artillery), None, None],
        },
        DivisionTemplate {
            id: "motorized_div".to_string(),
            owner_tag: tag.to_string(),
            name: "Motorized Division".to_string(),
            short_code: "MOT".to_string(),
            battalions: mot_bats,
            support: [Some(SupportKind::Recon), None, None],
        },
        DivisionTemplate {
            id: "armor_div".to_string(),
            owner_tag: tag.to_string(),
            name: "Armored Division".to_string(),
            short_code: "ARM".to_string(),
            battalions: arm_bats,
            support: [Some(SupportKind::Engineers), None, None],
        },
    ]
}
