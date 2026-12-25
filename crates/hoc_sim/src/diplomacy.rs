use std::collections::{BTreeMap, BTreeSet};

use bevy_ecs::prelude::Resource;
use hoc_data::diplomacy::{DiplomacyConfig, Ideology};
use hoc_data::map::{ProvinceKind, WorldMapData};
use serde::{Deserialize, Serialize};

use crate::economy::EconomyState;
use crate::graph::ProvinceGraph;
use crate::military::MilitaryState;

/// Runtime membership of an alliance/faction (Allies, Axis, Comintern, United Front).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactionState {
    pub id: String,
    pub name_key: String,
    pub leader_tag: String,
    pub color: [u8; 3],
    pub members: BTreeSet<String>,
}

/// Authoritative deterministic diplomacy state stored in the ECS world.
#[derive(Debug, Clone, PartialEq, Eq, Default, Resource, Serialize, Deserialize)]
pub struct DiplomacyState {
    pub config: Option<DiplomacyConfig>,
    /// Global escalation meter (`0..=100`).
    pub world_tension: u8,
    pub factions: BTreeMap<String, FactionState>,
    pub ideologies: BTreeMap<String, Ideology>,
    /// Bilateral military access `(grantor, grantee)`: grantee may march through grantor's land.
    pub military_access: BTreeSet<(String, String)>,
    pub victory_points: BTreeMap<u32, u16>,
    pub original_owners: BTreeMap<u32, String>,
    pub capitulated: BTreeSet<String>,
    /// Recent diplomacy & capitulation history for the UI log.
    pub log: Vec<String>,
}

impl DiplomacyState {
    pub fn initialize_from_map(map: &WorldMapData, config: &DiplomacyConfig) -> Self {
        let mut factions = BTreeMap::new();
        for f in &config.factions {
            let mut members = BTreeSet::new();
            for m in &f.initial_members {
                members.insert(m.clone());
            }
            factions.insert(
                f.id.clone(),
                FactionState {
                    id: f.id.clone(),
                    name_key: f.name_key.clone(),
                    leader_tag: f.leader_tag.clone(),
                    color: f.color,
                    members,
                },
            );
        }

        let mut ideologies = BTreeMap::new();
        for c in &map.countries {
            let id = config
                .initial_ideologies
                .get(&c.tag)
                .copied()
                .unwrap_or(Ideology::Neutral);
            ideologies.insert(c.tag.clone(), id);
        }

        let mut military_access = BTreeSet::new();
        for pair in &config.initial_access {
            military_access.insert((pair.grantor.clone(), pair.grantee.clone()));
        }

        let mut victory_points = BTreeMap::new();
        let mut original_owners = BTreeMap::new();
        for p in &map.provinces {
            if p.kind == ProvinceKind::Land {
                if p.victory_points > 0 {
                    victory_points.insert(p.id, p.victory_points);
                }
                if let Some(owner) = &p.owner_tag {
                    original_owners.insert(p.id, owner.clone());
                }
            }
        }

        Self {
            config: Some(config.clone()),
            world_tension: config.initial_world_tension,
            factions,
            ideologies,
            military_access,
            victory_points,
            original_owners,
            capitulated: BTreeSet::new(),
            log: Vec::new(),
        }
    }

    pub fn push_log(&mut self, entry: String) {
        self.log.push(entry);
        if self.log.len() > 40 {
            self.log.remove(0);
        }
    }

    pub fn add_tension(&mut self, delta: i16) {
        let next = i16::from(self.world_tension) + delta;
        self.world_tension = next.clamp(0, 100) as u8;
    }

    pub fn ideology(&self, tag: &str) -> Ideology {
        self.ideologies
            .get(tag)
            .copied()
            .unwrap_or(Ideology::Neutral)
    }

    pub fn country_faction(&self, tag: &str) -> Option<&str> {
        self.factions
            .values()
            .find(|f| f.members.contains(tag))
            .map(|f| f.id.as_str())
    }

    pub fn is_ally(&self, a: &str, b: &str) -> bool {
        if a == b {
            return true;
        }
        matches!(
            (self.country_faction(a), self.country_faction(b)),
            (Some(fa), Some(fb)) if fa == fb
        )
    }

    pub fn faction_members(&self, faction_id: &str) -> Vec<String> {
        self.factions
            .get(faction_id)
            .map(|f| f.members.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// Sums victory points controlled by all members of a faction.
    pub fn faction_victory_points(&self, faction_id: &str, military: &MilitaryState) -> u32 {
        let Some(f) = self.factions.get(faction_id) else {
            return 0;
        };
        let mut total = 0u32;
        for (&pid, &vp) in &self.victory_points {
            if let Some(ctrl) = military.controllers.get(&pid)
                && f.members.contains(ctrl)
            {
                total += u32::from(vp);
            }
        }
        total
    }

    pub fn country_exists(&self, tag: &str, military: &MilitaryState) -> bool {
        military.controllers.values().any(|c| c == tag)
    }

    pub fn has_access(&self, grantor: &str, grantee: &str) -> bool {
        if grantor == grantee || self.is_ally(grantor, grantee) {
            return true;
        }
        self.military_access
            .contains(&(grantor.to_string(), grantee.to_string()))
    }

    pub fn grant_access(&mut self, grantor: &str, grantee: &str) -> bool {
        if grantor == grantee {
            return false;
        }
        let ok = self
            .military_access
            .insert((grantor.to_string(), grantee.to_string()));
        if ok {
            self.push_log(format!("{grantor} granted access to {grantee}"));
        }
        ok
    }

    pub fn revoke_access(&mut self, grantor: &str, grantee: &str) -> bool {
        self.military_access
            .remove(&(grantor.to_string(), grantee.to_string()))
    }

    pub fn join_faction(
        &mut self,
        tag: &str,
        faction_id: &str,
        military: &mut MilitaryState,
    ) -> bool {
        if !self.factions.contains_key(faction_id) {
            return false;
        }
        if self.country_faction(tag) == Some(faction_id) {
            return false;
        }
        self.leave_faction(tag, military);
        let tension_add = self
            .config
            .as_ref()
            .map(|c| i16::from(c.join_faction_tension))
            .unwrap_or(5);
        if let Some(f) = self.factions.get_mut(faction_id) {
            f.members.insert(tag.to_string());
        }
        // Automatically align wars with existing faction members if the faction is already at war.
        let allies = self.faction_members(faction_id);
        let mut enemies = BTreeSet::new();
        for ally in &allies {
            if ally != tag {
                for e in military.wars_for(ally) {
                    enemies.insert(e);
                }
            }
        }
        for e in enemies {
            military.declare_war(tag, &e);
        }
        self.add_tension(tension_add);
        military.control_revision = military.control_revision.saturating_add(1);
        self.push_log(format!("{tag} joined {faction_id}"));
        true
    }

    pub fn leave_faction(&mut self, tag: &str, military: &mut MilitaryState) -> bool {
        let mut left = false;
        for f in self.factions.values_mut() {
            if f.members.remove(tag) {
                left = true;
            }
        }
        if left {
            military.control_revision = military.control_revision.saturating_add(1);
            self.push_log(format!("{tag} left faction"));
        }
        left
    }

    /// Declares war between `attacker` and `defender`, automatically calling `defender`'s faction allies.
    pub fn declare_war_with_allies(
        &mut self,
        attacker: &str,
        defender: &str,
        military: &mut MilitaryState,
    ) -> bool {
        if attacker == defender || self.is_ally(attacker, defender) {
            return false;
        }
        if !military.declare_war(attacker, defender) {
            return false;
        }
        let tension_add = self
            .config
            .as_ref()
            .map(|c| i16::from(c.declare_war_tension))
            .unwrap_or(10);
        self.add_tension(tension_add);
        self.push_log(format!("{attacker} declared war on {defender}"));

        // Call defender's faction allies automatically.
        if let Some(def_fid) = self.country_faction(defender).map(str::to_string) {
            for ally in self.faction_members(&def_fid) {
                if ally != defender && ally != attacker {
                    military.declare_war(attacker, &ally);
                }
            }
        }
        // Call attacker's faction allies automatically.
        if let Some(atk_fid) = self.country_faction(attacker).map(str::to_string) {
            for ally in self.faction_members(&atk_fid) {
                if ally != attacker && ally != defender {
                    military.declare_war(&ally, defender);
                    if let Some(def_fid) = self.country_faction(defender).map(str::to_string) {
                        for def_ally in self.faction_members(&def_fid) {
                            military.declare_war(&ally, &def_ally);
                        }
                    }
                }
            }
        }
        true
    }

    pub fn make_peace(&mut self, a: &str, b: &str, military: &mut MilitaryState) -> bool {
        if !military.make_peace(a, b) {
            return false;
        }
        let drop = self
            .config
            .as_ref()
            .map(|c| i16::from(c.peace_tension_drop))
            .unwrap_or(4);
        self.add_tension(-drop);
        self.push_log(format!("Peace treaty: {a} - {b}"));
        true
    }

    /// Transfers all territory and economy ownership of `loser` to `winner`, disbanding `loser`'s units.
    pub fn annex_country(
        &mut self,
        winner: &str,
        loser: &str,
        military: &mut MilitaryState,
        economy: &mut EconomyState,
        graph: &ProvinceGraph,
    ) -> usize {
        if winner == loser {
            return 0;
        }
        let provinces_to_transfer: Vec<u32> = military
            .controllers
            .iter()
            .filter(|(_, ctrl)| ctrl.as_str() == loser)
            .map(|(&pid, _)| pid)
            .collect();
        let count = provinces_to_transfer.len();
        for pid in &provinces_to_transfer {
            military.controllers.insert(*pid, winner.to_string());
            if let Some(pe) = economy.provinces.get_mut(pid) {
                pe.owner_tag = winner.to_string();
            }
        }
        let dead_divs: Vec<u64> = military
            .divisions
            .iter()
            .filter(|(_, d)| d.owner_tag == loser)
            .map(|(&id, _)| id)
            .collect();
        for id in dead_divs {
            military.divisions.remove(&id);
        }
        let wars = military.wars_for(loser);
        for enemy in wars {
            military.make_peace(loser, &enemy);
        }
        self.leave_faction(loser, military);
        self.capitulated.insert(loser.to_string());
        military.recompute_dockyards();
        military.recompute_supply(graph, economy);
        military.control_revision = military.control_revision.saturating_add(1);
        if count > 0 {
            self.push_log(format!("{winner} annexed {loser} ({count} prov.)"));
        }
        count
    }

    /// Checks daily if any country at war lost its capital and >= `surrender_vp_pct` of its VPs.
    pub fn check_capitulations(
        &mut self,
        military: &mut MilitaryState,
        economy: &mut EconomyState,
        graph: &ProvinceGraph,
    ) {
        let threshold_pct = u32::from(
            self.config
                .as_ref()
                .map(|c| c.surrender_vp_pct)
                .unwrap_or(65),
        );

        let tags_at_war: BTreeSet<String> = military
            .at_war
            .iter()
            .flat_map(|(a, b)| [a.clone(), b.clone()])
            .collect();

        let mut surrenders: Vec<(String, String)> = Vec::new();
        for tag in tags_at_war {
            if self.capitulated.contains(&tag) {
                continue;
            }
            let Some(&cap_pid) = military.capitals.get(&tag) else {
                continue;
            };
            let Some(cap_ctrl) = military.controllers.get(&cap_pid) else {
                continue;
            };
            if !military.are_at_war(&tag, cap_ctrl) {
                continue;
            }
            let winner = cap_ctrl.clone();

            // Compute fraction of `tag`'s original victory points currently controlled by enemies.
            let mut total_vp = 0u32;
            let mut lost_vp = 0u32;
            for (&pid, &vp) in &self.victory_points {
                if self.original_owners.get(&pid).map(String::as_str) == Some(tag.as_str()) {
                    total_vp += u32::from(vp);
                    if let Some(ctrl) = military.controllers.get(&pid)
                        && military.are_at_war(&tag, ctrl)
                    {
                        lost_vp += u32::from(vp);
                    }
                }
            }
            if total_vp == 0 || lost_vp * 100 >= total_vp * threshold_pct {
                surrenders.push((winner, tag));
            }
        }

        for (winner, loser) in surrenders {
            self.push_log(format!("{loser} capitulated to {winner}!"));
            self.annex_country(&winner, &loser, military, economy, graph);
        }
    }
}
