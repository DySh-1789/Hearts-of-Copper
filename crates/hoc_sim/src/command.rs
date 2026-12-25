use std::collections::{BTreeMap, BTreeSet, VecDeque};

use bevy_ecs::prelude::Resource;
use hoc_data::generals::{GeneralTrait, GeneralsConfig};
use hoc_data::map::{ProvinceKind, WorldMapData};
use serde::{Deserialize, Serialize};

use crate::diplomacy::DiplomacyState;
use crate::graph::{ProvinceGraph, ProvinceId};
use crate::math::SimFixed;
use crate::military::MilitaryState;
use crate::tech::TechModifiers;

/// Maximum divisions assignable to a single army (HoI4 corps/army standard).
pub const MAX_ARMY_DIVISIONS: usize = 24;

/// Maximum planning bonus percentage accumulated along an active frontline with an offensive goal.
pub const MAX_PLANNING_BONUS: u8 = 25;

/// Curated muted war-room colors assigned deterministically to newly formed armies.
const ARMY_PALETTE: [[u8; 3]; 8] = [
    [214, 152, 86],  // Brushed copper
    [106, 168, 128], // Sage green
    [104, 146, 192], // Steel blue
    [194, 96, 86],   // Muted crimson
    [176, 148, 196], // Dusty violet
    [186, 178, 106], // Brass khaki
    [98, 174, 178],  // Maritime teal
    [184, 132, 110], // Terracotta
];

/// Execution stance controlling when an army's offensive plan attacks enemy provinces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PlanAggression {
    Careful,
    #[default]
    Balanced,
    Aggressive,
}

impl PlanAggression {
    pub fn next(self) -> Self {
        match self {
            PlanAggression::Careful => PlanAggression::Balanced,
            PlanAggression::Balanced => PlanAggression::Aggressive,
            PlanAggression::Aggressive => PlanAggression::Careful,
        }
    }

    pub fn min_ratio_pct(self) -> u32 {
        match self {
            PlanAggression::Careful => 150,
            PlanAggression::Balanced => 115,
            PlanAggression::Aggressive => 85,
        }
    }

    pub fn min_org(self) -> SimFixed {
        match self {
            PlanAggression::Careful => SimFixed::from_num(26),
            PlanAggression::Balanced => SimFixed::from_num(18),
            PlanAggression::Aggressive => SimFixed::from_num(10),
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            PlanAggression::Careful => "C",
            PlanAggression::Balanced => "B",
            PlanAggression::Aggressive => "A",
        }
    }

    pub fn loc_key(self) -> &'static str {
        match self {
            PlanAggression::Careful => "army-agg-careful",
            PlanAggression::Balanced => "army-agg-balanced",
            PlanAggression::Aggressive => "army-agg-aggressive",
        }
    }
}

/// Runtime state of a general (historical or deterministically generated for minor nations).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeneralState {
    pub id: String,
    pub name: String,
    pub country_tag: String,
    pub attack: u8,
    pub defense: u8,
    pub logistics: u8,
    pub level: u8,
    pub xp: u32,
    pub traits: Vec<GeneralTrait>,
    pub portrait_color: [u8; 3],
    pub assigned_army_id: Option<u64>,
}

/// Commanded army group supporting frontline auto-distribution and offensive planning.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArmyState {
    pub id: u64,
    pub group_slot: Option<u8>,
    pub name: String,
    pub owner_tag: String,
    pub color: [u8; 3],
    pub general_id: Option<String>,
    pub division_ids: BTreeSet<u64>,
    pub frontline_enemy_tag: Option<String>,
    pub frontline_provinces: Vec<u32>,
    pub offensive_goal: Option<u32>,
    pub plan_active: bool,
    pub aggression: PlanAggression,
    pub planning_bonus: u8,
}

/// Additive integer percentage bonuses applied to a division from its general and army plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DivisionCommandBonus {
    pub attack_pct: u16,
    pub defense_pct: u16,
    pub speed_pct: u16,
    pub planning_pct: u16,
}

/// Authoritative deterministic state for generals, armies, frontlines, and battle plans.
#[derive(Debug, Clone, PartialEq, Eq, Default, Resource, Serialize, Deserialize)]
pub struct CommandState {
    pub generals: BTreeMap<String, GeneralState>,
    pub armies: BTreeMap<u64, ArmyState>,
    /// Divisions executing an explicit manual order; automation leaves them untouched until idle.
    pub manual_override_divs: BTreeSet<u64>,
    pub next_army_id: u64,
    pub next_general_seq: u64,
    pub last_frontline_rev: u64,
}

impl CommandState {
    /// Populates historical generals, generates fallback commanders for minors, and organizes
    /// each nation's starting divisions into its first army automatically.
    pub fn initialize_from_map(
        map: &WorldMapData,
        generals_cfg: &GeneralsConfig,
        military: &MilitaryState,
    ) -> Self {
        let mut state = Self {
            generals: BTreeMap::new(),
            armies: BTreeMap::new(),
            manual_override_divs: BTreeSet::new(),
            next_army_id: 1,
            next_general_seq: 1,
            last_frontline_rev: military.control_revision,
        };

        for gd in &generals_cfg.generals {
            let level = ((u16::from(gd.attack) + u16::from(gd.defense) + u16::from(gd.logistics))
                / 3)
            .clamp(1, 5) as u8;
            state.generals.insert(
                gd.id.clone(),
                GeneralState {
                    id: gd.id.clone(),
                    name: gd.name.clone(),
                    country_tag: gd.country_tag.clone(),
                    attack: gd.attack,
                    defense: gd.defense,
                    logistics: gd.logistics,
                    level,
                    xp: 0,
                    traits: gd.traits.clone(),
                    portrait_color: gd.portrait_color,
                    assigned_army_id: None,
                },
            );
        }

        // Ensure every country on the map has at least one commander.
        let mut tags: BTreeSet<String> = map.countries.iter().map(|c| c.tag.clone()).collect();
        for div in military.divisions.values() {
            tags.insert(div.owner_tag.clone());
        }
        for tag in &tags {
            let has_gen = state.generals.values().any(|g| g.country_tag == *tag);
            if !has_gen {
                state.spawn_generated_general(tag);
            }
        }

        // Group starting divisions into initial armies (up to 24 divisions per army).
        let mut divs_by_tag: BTreeMap<String, Vec<u64>> = BTreeMap::new();
        for div in military.divisions.values() {
            divs_by_tag
                .entry(div.owner_tag.clone())
                .or_default()
                .push(div.id);
        }
        for (tag, ids) in divs_by_tag {
            for (chunk_idx, chunk) in ids.chunks(MAX_ARMY_DIVISIONS).enumerate() {
                let army_name = format!("{tag} Army {}", chunk_idx + 1);
                let army_id = state.create_army(&tag, chunk, Some(army_name));
                if chunk_idx == 0 {
                    state.set_group_slot(army_id, Some(1));
                }
                let best_gen = state
                    .generals
                    .values()
                    .filter(|g| g.country_tag == tag && g.assigned_army_id.is_none())
                    .max_by_key(|g| (g.attack + g.defense + g.logistics, g.id.clone()))
                    .map(|g| g.id.clone());
                if let Some(gid) = best_gen {
                    state.assign_general(army_id, Some(&gid));
                }
            }
        }

        state
    }

    fn spawn_generated_general(&mut self, tag: &str) -> String {
        let seq = self.next_general_seq;
        self.next_general_seq = self.next_general_seq.saturating_add(1);
        let id = format!("{}_gen_{seq}", tag.to_ascii_lowercase());
        // Deterministic stat spread (2..=3) derived solely from tag bytes and sequence number.
        let hash: u32 = tag.bytes().fold(seq as u32, |acc, b| {
            acc.wrapping_mul(31).wrapping_add(u32::from(b))
        });
        let attack = 2 + (hash % 2) as u8;
        let defense = 2 + ((hash >> 2) % 2) as u8;
        let logistics = 2 + ((hash >> 4) % 2) as u8;
        let traits = if hash.is_multiple_of(2) {
            vec![GeneralTrait::InfantryExpert]
        } else {
            vec![GeneralTrait::DefensiveDoctrine]
        };
        let color = ARMY_PALETTE[(hash as usize) % ARMY_PALETTE.len()];
        self.generals.insert(
            id.clone(),
            GeneralState {
                id: id.clone(),
                name: format!("Gen. {tag}-{seq}"),
                country_tag: tag.to_string(),
                attack,
                defense,
                logistics,
                level: 2,
                xp: 0,
                traits,
                portrait_color: color,
                assigned_army_id: None,
            },
        );
        id
    }

    /// Creates a new army owned by `owner_tag`, moving up to `MAX_ARMY_DIVISIONS` divisions into it.
    pub fn create_army(&mut self, owner_tag: &str, div_ids: &[u64], name: Option<String>) -> u64 {
        let id = self.next_army_id.max(1);
        self.next_army_id = id.saturating_add(1);

        let same_owner_count = self
            .armies
            .values()
            .filter(|a| a.owner_tag == owner_tag)
            .count();
        let color = ARMY_PALETTE[(id.saturating_sub(1) as usize) % ARMY_PALETTE.len()];
        let army_name = name.unwrap_or_else(|| format!("Army {}", same_owner_count + 1));

        let mut assigned = BTreeSet::new();
        for &div_id in div_ids.iter().take(MAX_ARMY_DIVISIONS) {
            self.remove_division(div_id);
            assigned.insert(div_id);
        }

        self.armies.insert(
            id,
            ArmyState {
                id,
                group_slot: None,
                name: army_name,
                owner_tag: owner_tag.to_string(),
                color,
                general_id: None,
                division_ids: assigned,
                frontline_enemy_tag: None,
                frontline_provinces: Vec::new(),
                offensive_goal: None,
                plan_active: false,
                aggression: PlanAggression::Balanced,
                planning_bonus: 0,
            },
        );
        id
    }

    /// Deletes an army, unassigning its general while keeping all divisions alive.
    pub fn delete_army(&mut self, army_id: u64) -> bool {
        let Some(army) = self.armies.remove(&army_id) else {
            return false;
        };
        if let Some(gid) = army.general_id
            && let Some(g) = self.generals.get_mut(&gid)
            && g.assigned_army_id == Some(army_id)
        {
            g.assigned_army_id = None;
        }
        true
    }

    /// Moves selected divisions into `army_id`, respecting `MAX_ARMY_DIVISIONS`.
    pub fn assign_divisions(&mut self, army_id: u64, div_ids: &[u64]) -> usize {
        let Some(owner) = self.armies.get(&army_id).map(|a| a.owner_tag.clone()) else {
            return 0;
        };
        let mut added = 0usize;
        for &div_id in div_ids {
            let current_len = self
                .armies
                .get(&army_id)
                .map(|a| a.division_ids.len())
                .unwrap_or(MAX_ARMY_DIVISIONS);
            if current_len >= MAX_ARMY_DIVISIONS {
                break;
            }
            // Detach from any previous army belonging to the same nation.
            for other in self.armies.values_mut() {
                if other.owner_tag == owner && other.id != army_id {
                    other.division_ids.remove(&div_id);
                }
            }
            if let Some(army) = self.armies.get_mut(&army_id)
                && army.division_ids.insert(div_id)
            {
                added += 1;
            }
        }
        added
    }

    pub fn remove_division(&mut self, div_id: u64) {
        self.manual_override_divs.remove(&div_id);
        for army in self.armies.values_mut() {
            army.division_ids.remove(&div_id);
        }
    }

    /// Assigns (or unassigns) a country hotkey group `1..=9` to `army_id`.
    pub fn set_group_slot(&mut self, army_id: u64, slot: Option<u8>) {
        let Some(owner) = self.armies.get(&army_id).map(|a| a.owner_tag.clone()) else {
            return;
        };
        let normalized = slot.filter(|&s| (1..=9).contains(&s));
        if let Some(target_slot) = normalized {
            for other in self.armies.values_mut() {
                if other.owner_tag == owner
                    && other.id != army_id
                    && other.group_slot == Some(target_slot)
                {
                    other.group_slot = None;
                }
            }
        }
        if let Some(army) = self.armies.get_mut(&army_id) {
            army.group_slot = normalized;
        }
    }

    /// Finds the army owned by `owner_tag` bound to hotkey slot `1..=9`.
    pub fn army_in_slot(&self, owner_tag: &str, slot: u8) -> Option<&ArmyState> {
        self.armies
            .values()
            .find(|a| a.owner_tag == owner_tag && a.group_slot == Some(slot))
    }

    /// Finds which army currently owns `div_id`.
    pub fn army_for_division(&self, div_id: u64) -> Option<&ArmyState> {
        self.armies
            .values()
            .find(|a| a.division_ids.contains(&div_id))
    }

    /// Assigns a general to `army_id`, freeing any previous assignment cleanly.
    pub fn assign_general(&mut self, army_id: u64, general_id: Option<&str>) -> bool {
        let Some(owner) = self.armies.get(&army_id).map(|a| a.owner_tag.clone()) else {
            return false;
        };
        if let Some(gid) = general_id {
            let valid = self
                .generals
                .get(gid)
                .is_some_and(|g| g.country_tag == owner);
            if !valid {
                return false;
            }
        }

        // Unassign old general on this army.
        if let Some(old_gid) = self
            .armies
            .get_mut(&army_id)
            .and_then(|a| a.general_id.take())
            && let Some(old_g) = self.generals.get_mut(&old_gid)
        {
            old_g.assigned_army_id = None;
        }

        if let Some(new_gid) = general_id {
            // Detach from any previous army that held this general.
            if let Some(prev_army_id) = self.generals.get(new_gid).and_then(|g| g.assigned_army_id)
                && let Some(prev_army) = self.armies.get_mut(&prev_army_id)
            {
                prev_army.general_id = None;
            }
            if let Some(g) = self.generals.get_mut(new_gid) {
                g.assigned_army_id = Some(army_id);
            }
            if let Some(army) = self.armies.get_mut(&army_id) {
                army.general_id = Some(new_gid.to_string());
            }
        }
        true
    }

    /// Marks divisions as having an explicit manual player order so frontlines won't override them.
    pub fn mark_manual_order(&mut self, div_ids: &[u64]) {
        for &id in div_ids {
            self.manual_override_divs.insert(id);
        }
    }

    /// Attaches an army's frontline to the shared land border against `enemy_tag`.
    pub fn set_frontline(
        &mut self,
        army_id: u64,
        enemy_tag: Option<String>,
        military: &MilitaryState,
        graph: &ProvinceGraph,
    ) -> usize {
        let Some(owner) = self.armies.get(&army_id).map(|a| a.owner_tag.clone()) else {
            return 0;
        };
        let enemy = enemy_tag.filter(|t| t != &owner);
        let provs = match &enemy {
            Some(target) => compute_frontline_provinces(&owner, target, military, graph),
            None => Vec::new(),
        };
        let count = provs.len();
        if let Some(army) = self.armies.get_mut(&army_id) {
            army.frontline_enemy_tag = enemy;
            army.frontline_provinces = provs;
            if count == 0 {
                army.plan_active = false;
                army.planning_bonus = 0;
            }
        }
        count
    }

    /// Sets or clears the target province for an army's offensive battle plan.
    pub fn set_offensive_goal(&mut self, army_id: u64, goal_pid: Option<u32>) {
        if let Some(army) = self.armies.get_mut(&army_id) {
            if army.offensive_goal != goal_pid {
                army.offensive_goal = goal_pid;
                army.planning_bonus = 0;
            }
            if goal_pid.is_none() {
                army.plan_active = false;
            }
        }
    }

    /// Precomputes integer combat/movement bonuses for every division currently in an army.
    pub fn build_division_bonuses(
        &self,
        military: &MilitaryState,
    ) -> BTreeMap<u64, DivisionCommandBonus> {
        let mut out = BTreeMap::new();
        for army in self.armies.values() {
            let commander = army
                .general_id
                .as_deref()
                .and_then(|gid| self.generals.get(gid));
            let base_atk = commander.map(|g| u16::from(g.attack) * 4).unwrap_or(0);
            let base_def = commander.map(|g| u16::from(g.defense) * 4).unwrap_or(0);
            let base_spd = commander.map(|g| u16::from(g.logistics) * 3).unwrap_or(0);
            let traits = commander.map(|g| g.traits.as_slice()).unwrap_or(&[]);

            let has_panzer = traits.contains(&GeneralTrait::PanzerLeader);
            let has_inf = traits.contains(&GeneralTrait::InfantryExpert);
            let has_def = traits.contains(&GeneralTrait::DefensiveDoctrine);
            let has_org = traits.contains(&GeneralTrait::Organizer);
            let has_trick = traits.contains(&GeneralTrait::Trickster);

            for &div_id in &army.division_ids {
                let unit_type = military
                    .divisions
                    .get(&div_id)
                    .map(|d| d.unit_type.as_str())
                    .unwrap_or("");
                let is_armored = matches!(
                    unit_type,
                    "armor_div" | "heavy_armor_div" | "mech_infantry_div"
                );
                let is_inf = matches!(unit_type, "infantry_div" | "motorized_div");

                let mut attack_pct = base_atk;
                let mut defense_pct = base_def;
                let mut speed_pct = base_spd;

                if has_panzer && is_armored {
                    attack_pct = attack_pct.saturating_add(10);
                }
                if has_inf && is_inf {
                    attack_pct = attack_pct.saturating_add(8);
                }
                if has_def {
                    defense_pct = defense_pct.saturating_add(10);
                }
                if has_org {
                    speed_pct = speed_pct.saturating_add(5);
                }
                if has_trick {
                    attack_pct = attack_pct.saturating_add(4);
                    defense_pct = defense_pct.saturating_add(4);
                }

                out.insert(
                    div_id,
                    DivisionCommandBonus {
                        attack_pct,
                        defense_pct,
                        speed_pct,
                        planning_pct: u16::from(army.planning_bonus),
                    },
                );
            }
        }
        out
    }

    /// Awards deterministic combat XP to generals commanding divisions active in battles.
    pub fn award_battle_xp(&mut self, active_div_ids: &BTreeSet<u64>, amount: u32) {
        if active_div_ids.is_empty() || amount == 0 {
            return;
        }
        let mut active_generals: BTreeSet<String> = BTreeSet::new();
        for army in self.armies.values() {
            if let Some(gid) = &army.general_id
                && army
                    .division_ids
                    .iter()
                    .any(|id| active_div_ids.contains(id))
            {
                active_generals.insert(gid.clone());
            }
        }
        for gid in active_generals {
            if let Some(g) = self.generals.get_mut(&gid) {
                g.xp = g.xp.saturating_add(amount);
                let threshold = u32::from(g.level.max(1)) * 100;
                if g.level < 5 && g.xp >= threshold {
                    g.xp -= threshold;
                    g.level = g.level.saturating_add(1);
                    match g.level % 3 {
                        0 => g.attack = g.attack.saturating_add(1).min(5),
                        1 => g.defense = g.defense.saturating_add(1).min(5),
                        _ => g.logistics = g.logistics.saturating_add(1).min(5),
                    }
                }
            }
        }
    }

    /// Daily tick updating frontlines, planning bonuses, frontline distribution, and offensive plans.
    #[allow(clippy::too_many_arguments)]
    pub fn step_daily(
        &mut self,
        military: &mut MilitaryState,
        diplomacy: &DiplomacyState,
        graph: &ProvinceGraph,
        tech_mods: &BTreeMap<String, TechModifiers>,
    ) {
        // 1. Prune destroyed divisions and release manual overrides once units become idle.
        for army in self.armies.values_mut() {
            army.division_ids
                .retain(|id| military.divisions.contains_key(id));
        }
        self.manual_override_divs.retain(|id| {
            military
                .divisions
                .get(id)
                .is_some_and(|d| !d.path.is_empty() || d.in_combat)
        });

        // 2. Refresh frontlines when province control or war state changes.
        let rev_dirty = self.last_frontline_rev != military.control_revision;
        let army_ids: Vec<u64> = self.armies.keys().copied().collect();
        for army_id in &army_ids {
            if rev_dirty
                && let Some((owner, Some(enemy))) = self
                    .armies
                    .get(army_id)
                    .map(|a| (a.owner_tag.clone(), a.frontline_enemy_tag.clone()))
            {
                let provs = compute_frontline_provinces(&owner, &enemy, military, graph);
                if let Some(army) = self.armies.get_mut(army_id) {
                    army.frontline_provinces = provs;
                    if army.frontline_provinces.is_empty() {
                        army.plan_active = false;
                        army.planning_bonus = 0;
                    }
                }
            }
        }
        if rev_dirty {
            self.last_frontline_rev = military.control_revision;
        }

        // Precompute total division counts per province once for odds evaluation.
        let mut prov_div_map: BTreeMap<u32, BTreeMap<String, u32>> = BTreeMap::new();
        for div in military.divisions.values() {
            *prov_div_map
                .entry(div.province_id)
                .or_default()
                .entry(div.owner_tag.clone())
                .or_default() += 1;
        }

        // 3. Advance planning bonus, distribute divisions along frontlines, and run active plans.
        for army_id in army_ids {
            let Some(army_snap) = self.armies.get(&army_id).cloned() else {
                continue;
            };
            if army_snap.frontline_provinces.is_empty() || army_snap.division_ids.is_empty() {
                if let Some(army) = self.armies.get_mut(&army_id)
                    && army.planning_bonus > 0
                {
                    army.planning_bonus = army.planning_bonus.saturating_sub(1);
                }
                continue;
            }

            let front_set: BTreeSet<u32> = army_snap.frontline_provinces.iter().copied().collect();

            // Count how many assigned divisions currently sit on (or are marching to) each front tile.
            let mut front_load: BTreeMap<u32, u32> = army_snap
                .frontline_provinces
                .iter()
                .map(|&p| (p, 0u32))
                .collect();
            let mut idle_off_front: Vec<u64> = Vec::new();
            let mut idle_on_front: BTreeMap<u32, Vec<u64>> = BTreeMap::new();
            let mut any_advancing = false;

            for &div_id in &army_snap.division_ids {
                let Some(div) = military.divisions.get(&div_id) else {
                    continue;
                };
                if front_set.contains(&div.province_id) {
                    *front_load.entry(div.province_id).or_default() += 1;
                } else if let Some(&dest) = div.path.last()
                    && front_set.contains(&dest)
                {
                    *front_load.entry(dest).or_default() += 1;
                }
                if !div.path.is_empty() {
                    any_advancing = true;
                }
                if self.manual_override_divs.contains(&div_id)
                    || !div.path.is_empty()
                    || div.in_combat
                    || div.is_embarked
                {
                    continue;
                }
                if front_set.contains(&div.province_id) {
                    idle_on_front
                        .entry(div.province_id)
                        .or_default()
                        .push(div_id);
                } else {
                    idle_off_front.push(div_id);
                }
            }

            // Update planning bonus (`0..=25`).
            if let Some(army) = self.armies.get_mut(&army_id) {
                if army.offensive_goal.is_some() {
                    if !army.plan_active {
                        army.planning_bonus = army
                            .planning_bonus
                            .saturating_add(2)
                            .min(MAX_PLANNING_BONUS);
                    } else if any_advancing {
                        army.planning_bonus = army.planning_bonus.saturating_sub(1);
                    } else {
                        army.planning_bonus = army
                            .planning_bonus
                            .saturating_add(1)
                            .min(MAX_PLANNING_BONUS);
                    }
                } else {
                    army.planning_bonus = army.planning_bonus.saturating_sub(1);
                }
            }

            // Send idle off-front divisions to the least-occupied frontline province.
            for div_id in idle_off_front.into_iter().take(6) {
                if let Some((&target_pid, _)) =
                    front_load.iter().min_by_key(|&(&pid, &cnt)| (cnt, pid))
                    && military.order_move_with_context(
                        &[div_id],
                        target_pid,
                        graph,
                        Some(diplomacy),
                        tech_mods,
                    ) > 0
                {
                    *front_load.entry(target_pid).or_default() += 1;
                }
            }

            // Fill empty frontline gaps from crowded frontline tiles (`>= 2` idle divisions).
            let empty_tiles: Vec<u32> = front_load
                .iter()
                .filter(|&(_, &cnt)| cnt == 0)
                .map(|(&pid, _)| pid)
                .collect();
            for gap_pid in empty_tiles {
                let donor = idle_on_front
                    .iter_mut()
                    .find(|(_, ids)| ids.len() >= 2)
                    .and_then(|(src_pid, ids)| {
                        let d = ids.pop()?;
                        Some((*src_pid, d))
                    });
                if let Some((_, div_id)) = donor {
                    military.order_move_with_context(
                        &[div_id],
                        gap_pid,
                        graph,
                        Some(diplomacy),
                        tech_mods,
                    );
                }
            }

            // Execute offensive battle plan when active and at war across this frontline.
            if !army_snap.plan_active {
                continue;
            }
            let Some(goal_pid) = army_snap.offensive_goal else {
                continue;
            };
            let target_dist =
                compute_enemy_distance_field(goal_pid, &army_snap.owner_tag, military, graph);
            let min_ratio = army_snap.aggression.min_ratio_pct();
            let min_org = army_snap.aggression.min_org();

            for (pid, div_ids) in idle_on_front {
                let ready: Vec<u64> = div_ids
                    .into_iter()
                    .filter(|id| {
                        military
                            .divisions
                            .get(id)
                            .is_some_and(|d| d.in_supply && d.org >= min_org)
                    })
                    .collect();
                if ready.is_empty() {
                    continue;
                }
                let friendly_cnt = ready.len() as u32;
                let mut candidates: Vec<(u32, u32, u32)> = Vec::new(); // (dist_to_goal, enemy_cnt, target_pid)
                for &nb in graph.neighbors(ProvinceId(pid)) {
                    if !military
                        .province_nav
                        .get(&nb.0)
                        .is_some_and(|n| n.kind == ProvinceKind::Land)
                    {
                        continue;
                    }
                    let Some(nb_ctrl) = military.controllers.get(&nb.0) else {
                        continue;
                    };
                    if !military.are_at_war(&army_snap.owner_tag, nb_ctrl) {
                        continue;
                    }
                    let enemy_cnt: u32 = prov_div_map
                        .get(&nb.0)
                        .map(|m| {
                            m.iter()
                                .filter(|(dt, _)| military.are_at_war(&army_snap.owner_tag, dt))
                                .map(|(_, c)| *c)
                                .sum()
                        })
                        .unwrap_or(0);
                    if enemy_cnt == 0 || friendly_cnt * 100 >= enemy_cnt * min_ratio {
                        let dist = target_dist.get(&nb.0).copied().unwrap_or(999);
                        candidates.push((dist, enemy_cnt, nb.0));
                    }
                }
                candidates.sort();
                if let Some(&(_, enemy_cnt, target_pid)) = candidates.first() {
                    let send = if enemy_cnt == 0 && ready.len() >= 2 {
                        ready[..1].to_vec()
                    } else {
                        ready
                    };
                    military.order_move_with_context(
                        &send,
                        target_pid,
                        graph,
                        Some(diplomacy),
                        tech_mods,
                    );
                }
            }
        }
    }
}

/// Computes all land provinces controlled by `owner_tag` bordering land controlled by `enemy_tag`.
pub fn compute_frontline_provinces(
    owner_tag: &str,
    enemy_tag: &str,
    military: &MilitaryState,
    graph: &ProvinceGraph,
) -> Vec<u32> {
    if owner_tag == enemy_tag {
        return Vec::new();
    }
    let mut border = Vec::new();
    for (&pid, ctrl) in &military.controllers {
        if ctrl != owner_tag {
            continue;
        }
        if !military
            .province_nav
            .get(&pid)
            .is_some_and(|n| n.kind == ProvinceKind::Land)
        {
            continue;
        }
        let touches_enemy = graph.neighbors(ProvinceId(pid)).iter().any(|nb| {
            military
                .province_nav
                .get(&nb.0)
                .is_some_and(|n| n.kind == ProvinceKind::Land)
                && military.controllers.get(&nb.0).map(String::as_str) == Some(enemy_tag)
        });
        if touches_enemy {
            border.push(pid);
        }
    }
    border.sort_unstable();
    border
}

/// BFS distance field radiating from `goal_pid` across non-friendly provinces so armies push
/// toward the chosen offensive target smoothly.
fn compute_enemy_distance_field(
    goal_pid: u32,
    owner_tag: &str,
    military: &MilitaryState,
    graph: &ProvinceGraph,
) -> BTreeMap<u32, u32> {
    let mut dist = BTreeMap::new();
    let mut q = VecDeque::new();
    dist.insert(goal_pid, 0);
    q.push_back(goal_pid);
    let mut visited_cap = 0usize;
    while let Some(cur) = q.pop_front() {
        visited_cap += 1;
        if visited_cap > 800 {
            break;
        }
        let d = dist[&cur];
        for &nb in graph.neighbors(ProvinceId(cur)) {
            if dist.contains_key(&nb.0) {
                continue;
            }
            if !military
                .province_nav
                .get(&nb.0)
                .is_some_and(|n| n.kind == ProvinceKind::Land)
            {
                continue;
            }
            let nb_ctrl = military.controllers.get(&nb.0).map(String::as_str);
            if nb_ctrl.is_some_and(|c| c != owner_tag && military.are_at_war(owner_tag, c)) {
                dist.insert(nb.0, d + 1);
                q.push_back(nb.0);
            }
        }
    }
    dist
}
