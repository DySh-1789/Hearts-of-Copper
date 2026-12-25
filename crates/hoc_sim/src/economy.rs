use std::collections::BTreeMap;

use bevy_ecs::prelude::{Res, ResMut, Resource};
use hoc_data::economy::{BuildingKind, EconomyConfig, ResourceBundleDef};
use hoc_data::map::{ProvinceKind, TerrainType, WorldMapData};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::clock::SimClock;
use crate::math::SimFixed;

/// Resource types simulated daily across provinces, stockpiles, and trade deals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ResourceKind {
    Energy,
    Metal,
    Rares,
    Oil,
    Supplies,
}

impl ResourceKind {
    pub const ALL: [ResourceKind; 5] = [
        ResourceKind::Energy,
        ResourceKind::Metal,
        ResourceKind::Rares,
        ResourceKind::Oil,
        ResourceKind::Supplies,
    ];
}

/// Deterministic fixed-point stockpile or daily flow of economic resources.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Stockpile {
    pub energy: SimFixed,
    pub metal: SimFixed,
    pub rares: SimFixed,
    pub oil: SimFixed,
    pub supplies: SimFixed,
}

impl Stockpile {
    pub fn from_def(def: ResourceBundleDef) -> Self {
        Self {
            energy: SimFixed::from_num(def.energy),
            metal: SimFixed::from_num(def.metal),
            rares: SimFixed::from_num(def.rares),
            oil: SimFixed::from_num(def.oil),
            supplies: SimFixed::from_num(def.supplies),
        }
    }

    pub fn get(&self, kind: ResourceKind) -> SimFixed {
        match kind {
            ResourceKind::Energy => self.energy,
            ResourceKind::Metal => self.metal,
            ResourceKind::Rares => self.rares,
            ResourceKind::Oil => self.oil,
            ResourceKind::Supplies => self.supplies,
        }
    }

    pub fn get_mut(&mut self, kind: ResourceKind) -> &mut SimFixed {
        match kind {
            ResourceKind::Energy => &mut self.energy,
            ResourceKind::Metal => &mut self.metal,
            ResourceKind::Rares => &mut self.rares,
            ResourceKind::Oil => &mut self.oil,
            ResourceKind::Supplies => &mut self.supplies,
        }
    }

    pub fn add_assign(&mut self, other: &Self) {
        self.energy += other.energy;
        self.metal += other.metal;
        self.rares += other.rares;
        self.oil += other.oil;
        self.supplies += other.supplies;
    }

    pub fn sub(&self, other: &Self) -> Self {
        Self {
            energy: self.energy - other.energy,
            metal: self.metal - other.metal,
            rares: self.rares - other.rares,
            oil: self.oil - other.oil,
            supplies: self.supplies - other.supplies,
        }
    }
}

/// Victoria-lite population strata affecting satisfaction and mobilization.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PopStratum {
    Peasants,
    Workers,
    Clerks,
}

impl PopStratum {
    pub const ALL: [PopStratum; 3] = [
        PopStratum::Peasants,
        PopStratum::Workers,
        PopStratum::Clerks,
    ];
}

/// Population stratum count (in thousands) and satisfaction (`0..=100`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PopState {
    pub stratum: PopStratum,
    pub count_thousands: u64,
    pub satisfaction: SimFixed,
}

/// Economic profile and provincial construction levels of a single land province.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProvinceEcon {
    pub province_id: u32,
    pub owner_tag: String,
    pub population_thousands: u64,
    pub base_ic: u16,
    pub infra_level: u8,
    pub fort_level: u8,
    pub port_level: u8,
    pub aa_level: u8,
    pub deposits: Stockpile,
}

/// A single item queued in a country's industrial production line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductionOrder {
    pub id: u64,
    pub item_id: String,
    pub target_province: Option<u32>,
    pub cost_ic_days: SimFixed,
    pub progress_ic_days: SimFixed,
    pub manpower_cost_k: u64,
    pub adds_province_ic: u16,
    pub adds_building: Option<BuildingKind>,
}

/// Bilateral daily resource exchange agreement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TradeDeal {
    pub id: u64,
    pub exporter: String,
    pub importer: String,
    pub export_kind: ResourceKind,
    pub export_amount: SimFixed,
    pub import_kind: ResourceKind,
    pub import_amount: SimFixed,
}

/// Full daily-updated economic state of a country.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CountryEcon {
    pub tag: String,
    pub stockpile: Stockpile,
    pub daily_delta: Stockpile,
    pub base_ic: SimFixed,
    pub effective_ic: SimFixed,
    pub required_consumer_ic: SimFixed,
    pub ic_used_consumer: SimFixed,
    pub ic_used_production: SimFixed,
    pub ic_used_supplies: SimFixed,
    pub consumer_demand_pct: u8,
    pub consumer_share_pct: u8,
    pub production_share_pct: u8,
    pub supplies_share_pct: u8,
    pub manpower_pool_k: SimFixed,
    pub pops: [PopState; 3],
    pub queue: Vec<ProductionOrder>,
    pub completed_items: BTreeMap<String, u32>,
    pub resource_bonus: Stockpile,
    pub ic_bonus: u16,
    pub next_order_id: u64,
}

impl CountryEcon {
    /// Weighted average satisfaction (`0..=100`) across all population strata.
    pub fn avg_satisfaction(&self) -> SimFixed {
        let mut total_pop = 0u64;
        let mut weighted = SimFixed::ZERO;
        for pop in &self.pops {
            total_pop += pop.count_thousands;
            weighted += pop.satisfaction * SimFixed::from_num(pop.count_thousands);
        }
        if total_pop == 0 {
            return SimFixed::from_num(50);
        }
        weighted / SimFixed::from_num(total_pop)
    }

    /// Sets IC slider percentages, deterministically normalizing them to sum to 100.
    pub fn set_ic_shares(&mut self, consumer: u8, production: u8, supplies: u8) {
        let sum = u32::from(consumer) + u32::from(production) + u32::from(supplies);
        if sum == 0 {
            self.consumer_share_pct = 25;
            self.production_share_pct = 55;
            self.supplies_share_pct = 20;
            return;
        }
        let c = ((u32::from(consumer) * 100) / sum) as u8;
        let p = ((u32::from(production) * 100) / sum) as u8;
        let s = 100u8.saturating_sub(c).saturating_sub(p);
        self.consumer_share_pct = c;
        self.production_share_pct = p;
        self.supplies_share_pct = s;
    }
}

#[derive(Debug, Error)]
pub enum EconError {
    #[error("unknown country '{0}'")]
    UnknownCountry(String),

    #[error("unknown production item '{0}'")]
    UnknownItem(String),

    #[error("insufficient manpower: need {need}k, have {have}k")]
    InsufficientManpower { need: u64, have: u64 },

    #[error("invalid trade deal: {0}")]
    InvalidTrade(String),
}

/// Authoritative deterministic economy resource stored in the ECS world.
#[derive(Debug, Clone, PartialEq, Eq, Default, Resource, Serialize, Deserialize)]
pub struct EconomyState {
    pub config: Option<EconomyConfig>,
    pub countries: BTreeMap<String, CountryEcon>,
    pub provinces: BTreeMap<u32, ProvinceEcon>,
    pub trades: Vec<TradeDeal>,
    pub next_trade_id: u64,
    pub days_simulated: u64,
    /// Completed unit production items `(owner_tag, unit_type_id, target_province)` awaiting spawn.
    pub pending_spawns: Vec<(String, String, Option<u32>)>,
    /// Completed air wing items `(owner_tag, item_id, target_province)` awaiting deployment.
    pub pending_air_spawns: Vec<(String, String, Option<u32>)>,
    /// Completed warship items `(owner_tag, item_id, target_province)` awaiting commissioning.
    pub pending_naval_spawns: Vec<(String, String, Option<u32>)>,
    /// Set when a naval port finishes so military dockyard totals recompute cleanly.
    pub pending_port_recompute: bool,
}

impl EconomyState {
    /// Initializes province deposits, population, IC, and country stockpiles from map & RON config.
    pub fn initialize_from_map(map: &WorldMapData, config: &EconomyConfig) -> Self {
        let mut provinces = BTreeMap::new();
        let mut country_pop_k: BTreeMap<String, u64> = BTreeMap::new();
        let mut country_prov_ic: BTreeMap<String, u32> = BTreeMap::new();

        for prov in &map.provinces {
            if prov.kind != ProvinceKind::Land {
                continue;
            }
            let Some(owner) = &prov.owner_tag else {
                continue;
            };
            let is_major = map
                .countries
                .iter()
                .find(|c| &c.tag == owner)
                .is_some_and(|c| c.is_major);

            let (pop_k, base_ic, deposits) = derive_province_econ(
                prov.id,
                prov.terrain,
                prov.is_capital,
                prov.is_coastal,
                prov.victory_points,
                is_major,
            );
            let infra_level = if prov.is_capital || prov.terrain == TerrainType::Urban {
                3
            } else if prov.victory_points >= 5 {
                2
            } else {
                1
            };
            let fort_level = if prov.is_capital && is_major { 1 } else { 0 };
            let aa_level = if prov.is_capital && is_major { 1 } else { 0 };
            let port_level = if prov.is_coastal {
                if is_major && (prov.is_capital || prov.victory_points >= 5) {
                    2
                } else {
                    1
                }
            } else {
                0
            };

            *country_pop_k.entry(owner.clone()).or_default() += pop_k;
            *country_prov_ic.entry(owner.clone()).or_default() += u32::from(base_ic);

            provinces.insert(
                prov.id,
                ProvinceEcon {
                    province_id: prov.id,
                    owner_tag: owner.clone(),
                    population_thousands: pop_k,
                    base_ic,
                    infra_level,
                    fort_level,
                    port_level,
                    aa_level,
                    deposits,
                },
            );
        }

        let mut countries = BTreeMap::new();
        for cmeta in &map.countries {
            let profile = config.country_profiles.get(&cmeta.tag);
            let stockpile_def = profile
                .map(|p| p.stockpile)
                .unwrap_or(config.default_stockpile);
            let shares = profile.map(|p| p.shares).unwrap_or(config.default_shares);
            let demand_pct = profile
                .map(|p| p.consumer_demand_pct)
                .unwrap_or(config.default_consumer_demand_pct);
            let bonus_ic = profile.map(|p| p.ic_bonus).unwrap_or(0);
            let resource_bonus = profile
                .map(|p| Stockpile::from_def(p.resource_bonus))
                .unwrap_or_default();
            let starting_mp = profile.map(|p| p.starting_manpower_k).unwrap_or_else(|| {
                let est = country_pop_k.get(&cmeta.tag).copied().unwrap_or(100) / 100;
                est.max(25) as u32
            });
            let init_sat = profile.map(|p| p.initial_satisfaction_pct).unwrap_or(60);

            let pop_total_k = profile
                .map(|p| u64::from(p.pop_millions) * 1000)
                .unwrap_or_else(|| country_pop_k.get(&cmeta.tag).copied().unwrap_or(500));
            let peasants = (pop_total_k * 55) / 100;
            let workers = (pop_total_k * 32) / 100;
            let clerks = pop_total_k.saturating_sub(peasants + workers);

            let base_ic_val =
                country_prov_ic.get(&cmeta.tag).copied().unwrap_or(0) + u32::from(bonus_ic);
            let base_ic = SimFixed::from_num(base_ic_val.max(1));
            let sat_fx = SimFixed::from_num(init_sat);

            let mut ce = CountryEcon {
                tag: cmeta.tag.clone(),
                stockpile: Stockpile::from_def(stockpile_def),
                daily_delta: Stockpile::default(),
                base_ic,
                effective_ic: base_ic,
                required_consumer_ic: base_ic * SimFixed::from_num(demand_pct) / 100,
                ic_used_consumer: SimFixed::ZERO,
                ic_used_production: SimFixed::ZERO,
                ic_used_supplies: SimFixed::ZERO,
                consumer_demand_pct: demand_pct,
                consumer_share_pct: shares.consumer,
                production_share_pct: shares.production,
                supplies_share_pct: shares.supplies,
                manpower_pool_k: SimFixed::from_num(starting_mp),
                pops: [
                    PopState {
                        stratum: PopStratum::Peasants,
                        count_thousands: peasants,
                        satisfaction: sat_fx,
                    },
                    PopState {
                        stratum: PopStratum::Workers,
                        count_thousands: workers,
                        satisfaction: sat_fx,
                    },
                    PopState {
                        stratum: PopStratum::Clerks,
                        count_thousands: clerks,
                        satisfaction: sat_fx,
                    },
                ],
                queue: Vec::new(),
                completed_items: BTreeMap::new(),
                resource_bonus,
                ic_bonus: bonus_ic,
                next_order_id: 1,
            };
            ce.set_ic_shares(shares.consumer, shares.production, shares.supplies);
            countries.insert(cmeta.tag.clone(), ce);
        }

        Self {
            config: Some(config.clone()),
            countries,
            provinces,
            trades: Vec::new(),
            next_trade_id: 1,
            days_simulated: 0,
            pending_spawns: Vec::new(),
            pending_air_spawns: Vec::new(),
            pending_naval_spawns: Vec::new(),
            pending_port_recompute: false,
        }
    }

    pub fn enqueue_production(
        &mut self,
        tag: &str,
        item_id: &str,
        target_province: Option<u32>,
    ) -> Result<u64, EconError> {
        let Some(cfg) = self.config.clone() else {
            return Err(EconError::UnknownItem(item_id.to_string()));
        };
        let Some(item) = cfg.item(item_id) else {
            return Err(EconError::UnknownItem(item_id.to_string()));
        };
        let Some(country) = self.countries.get_mut(tag) else {
            return Err(EconError::UnknownCountry(tag.to_string()));
        };

        let mp_need = u64::from(item.manpower_thousands);
        let mp_have = country.manpower_pool_k.to_num::<i64>().max(0) as u64;
        if mp_have < mp_need {
            return Err(EconError::InsufficientManpower {
                need: mp_need,
                have: mp_have,
            });
        }
        country.manpower_pool_k -= SimFixed::from_num(mp_need);

        let id = country.next_order_id;
        country.next_order_id += 1;
        let inferred_building = item
            .adds_building
            .or_else(|| (item.adds_province_ic > 0).then_some(BuildingKind::Factory));
        country.queue.push(ProductionOrder {
            id,
            item_id: item.id.clone(),
            target_province,
            cost_ic_days: SimFixed::from_num(item.cost_ic_days),
            progress_ic_days: SimFixed::ZERO,
            manpower_cost_k: mp_need,
            adds_province_ic: item.adds_province_ic,
            adds_building: inferred_building,
        });
        Ok(id)
    }

    pub fn cancel_production(&mut self, tag: &str, order_id: u64) -> bool {
        let Some(country) = self.countries.get_mut(tag) else {
            return false;
        };
        let Some(pos) = country.queue.iter().position(|o| o.id == order_id) else {
            return false;
        };
        let removed = country.queue.remove(pos);
        // Refund manpower on cancellation.
        country.manpower_pool_k += SimFixed::from_num(removed.manpower_cost_k);
        true
    }

    pub fn create_trade(
        &mut self,
        exporter: &str,
        importer: &str,
        export_kind: ResourceKind,
        export_amount: u32,
        import_kind: ResourceKind,
        import_amount: u32,
    ) -> Result<u64, EconError> {
        if exporter == importer {
            return Err(EconError::InvalidTrade(
                "exporter and importer must differ".to_string(),
            ));
        }
        if !self.countries.contains_key(exporter) {
            return Err(EconError::UnknownCountry(exporter.to_string()));
        }
        if !self.countries.contains_key(importer) {
            return Err(EconError::UnknownCountry(importer.to_string()));
        }
        if export_amount == 0 && import_amount == 0 {
            return Err(EconError::InvalidTrade(
                "trade amounts cannot both be zero".to_string(),
            ));
        }
        let id = self.next_trade_id;
        self.next_trade_id += 1;
        self.trades.push(TradeDeal {
            id,
            exporter: exporter.to_string(),
            importer: importer.to_string(),
            export_kind,
            export_amount: SimFixed::from_num(export_amount),
            import_kind,
            import_amount: SimFixed::from_num(import_amount),
        });
        Ok(id)
    }

    pub fn cancel_trade(&mut self, trade_id: u64) -> bool {
        if let Some(pos) = self.trades.iter().position(|t| t.id == trade_id) {
            self.trades.remove(pos);
            return true;
        }
        false
    }

    /// Runs one deterministic daily economic tick with zero external tech modifiers.
    pub fn step_day(&mut self) {
        self.step_day_with_mods(&BTreeMap::new());
    }

    /// Runs one deterministic daily economic tick for all countries, applying tech bonuses.
    pub fn step_day_with_mods(&mut self, tech_mods: &BTreeMap<String, crate::tech::TechModifiers>) {
        let Some(cfg) = self.config.clone() else {
            return;
        };

        let energy_rate = SimFixed::from_num(cfg.ic_energy_tenths) / 10;
        let metal_rate = SimFixed::from_num(cfg.ic_metal_tenths) / 10;
        let rares_rate = SimFixed::from_num(cfg.ic_rares_tenths) / 10;
        let supplies_rate = SimFixed::from_num(cfg.supplies_per_ic_tenths) / 10;
        let mp_rate = SimFixed::from_num(cfg.manpower_growth_per_million_tenths) / 10;

        // 1. Aggregate owned province deposits, IC, and population deterministically.
        let mut extracted: BTreeMap<String, Stockpile> = BTreeMap::new();
        let mut prov_ic_sum: BTreeMap<String, u32> = BTreeMap::new();
        let mut prov_pop_k: BTreeMap<String, u64> = BTreeMap::new();

        for prov in self.provinces.values() {
            extracted
                .entry(prov.owner_tag.clone())
                .or_default()
                .add_assign(&prov.deposits);
            *prov_ic_sum.entry(prov.owner_tag.clone()).or_default() += u32::from(prov.base_ic);
            *prov_pop_k.entry(prov.owner_tag.clone()).or_default() += prov.population_thousands;
        }

        let prev_stockpiles: BTreeMap<String, Stockpile> = self
            .countries
            .iter()
            .map(|(t, c)| (t.clone(), c.stockpile))
            .collect();

        for (tag, country) in &mut self.countries {
            if let Some(ext) = extracted.get(tag) {
                country.stockpile.add_assign(ext);
            }
            country.stockpile.add_assign(&country.resource_bonus);
            let total_base_ic =
                prov_ic_sum.get(tag).copied().unwrap_or(0) + u32::from(country.ic_bonus);
            country.base_ic = SimFixed::from_num(total_base_ic.max(1));
        }

        // 2. Execute bilateral trade deals in deterministic ID order.
        let deals = self.trades.clone();
        for deal in deals {
            let exp_have = self
                .countries
                .get(&deal.exporter)
                .map(|c| c.stockpile.get(deal.export_kind))
                .unwrap_or(SimFixed::ZERO);
            let imp_have = self
                .countries
                .get(&deal.importer)
                .map(|c| c.stockpile.get(deal.import_kind))
                .unwrap_or(SimFixed::ZERO);
            if exp_have >= deal.export_amount && imp_have >= deal.import_amount {
                if let Some(exp) = self.countries.get_mut(&deal.exporter) {
                    *exp.stockpile.get_mut(deal.export_kind) -= deal.export_amount;
                    *exp.stockpile.get_mut(deal.import_kind) += deal.import_amount;
                }
                if let Some(imp) = self.countries.get_mut(&deal.importer) {
                    *imp.stockpile.get_mut(deal.import_kind) -= deal.import_amount;
                    *imp.stockpile.get_mut(deal.export_kind) += deal.export_amount;
                }
            }
        }

        // 3. Per-country IC activation, POP satisfaction, supplies, manpower, and production queue.
        let mut building_upgrades: Vec<(u32, BuildingKind)> = Vec::new();
        let mut spawned_units: Vec<(String, String, Option<u32>)> = Vec::new();
        for (tag, country) in &mut self.countries {
            let mut active_ic = country.base_ic;
            if energy_rate > SimFixed::ZERO {
                active_ic = active_ic.min(country.stockpile.energy / energy_rate);
            }
            if metal_rate > SimFixed::ZERO {
                active_ic = active_ic.min(country.stockpile.metal / metal_rate);
            }
            if rares_rate > SimFixed::ZERO {
                active_ic = active_ic.min(country.stockpile.rares / rares_rate);
            }
            active_ic = active_ic.max(SimFixed::ZERO);

            country.stockpile.energy -= active_ic * energy_rate;
            country.stockpile.metal -= active_ic * metal_rate;
            country.stockpile.rares -= active_ic * rares_rate;

            // Satisfaction and Industry tech modify industrial efficiency deterministically.
            let tm = tech_mods.get(tag).copied().unwrap_or_default();
            let sat = country.avg_satisfaction();
            let sat_mult = (SimFixed::from_num(80) + sat * 3 / 10) / 100;
            let ic_tech_mult = SimFixed::from_num(100 + u32::from(tm.ic_efficiency_pct)) / 100;
            let eff_ic = (active_ic * sat_mult * ic_tech_mult).max(SimFixed::ZERO);
            country.effective_ic = eff_ic;

            let req_consumer =
                country.base_ic * SimFixed::from_num(country.consumer_demand_pct) / 100;
            country.required_consumer_ic = req_consumer;

            let ic_cons = eff_ic * SimFixed::from_num(country.consumer_share_pct) / 100;
            let ic_prod = eff_ic * SimFixed::from_num(country.production_share_pct) / 100;
            let ic_sup = (eff_ic - ic_cons - ic_prod).max(SimFixed::ZERO);
            country.ic_used_consumer = ic_cons;
            country.ic_used_production = ic_prod;
            country.ic_used_supplies = ic_sup;

            // Victoria-lite POP satisfaction update based on consumer goods coverage.
            let sat_delta = if ic_cons >= req_consumer {
                SimFixed::from_num(1) / 5 // +0.2/day toward 100
            } else {
                -(SimFixed::from_num(2) / 5) // -0.4/day toward 0
            };
            for pop in &mut country.pops {
                pop.satisfaction =
                    (pop.satisfaction + sat_delta).clamp(SimFixed::ZERO, SimFixed::from_num(100));
            }

            // Supplies production (modified by Industry tech).
            let sup_tech_mult = SimFixed::from_num(100 + u32::from(tm.supply_output_pct)) / 100;
            country.stockpile.supplies += ic_sup * supplies_rate * sup_tech_mult;

            // Daily manpower growth from population (modified by mobilization tech).
            let total_pop_k: u64 = country
                .pops
                .iter()
                .map(|p| p.count_thousands)
                .sum::<u64>()
                .max(prov_pop_k.get(tag).copied().unwrap_or(0));
            let pop_millions = SimFixed::from_num(total_pop_k) / 1000;
            let mp_tech_mult = SimFixed::from_num(100 + u32::from(tm.manpower_growth_pct)) / 100;
            country.manpower_pool_k += pop_millions * mp_rate * mp_tech_mult;

            // FIFO production queue execution.
            let mut budget = ic_prod;
            let mut i = 0usize;
            while budget > SimFixed::ZERO && i < country.queue.len() {
                let remaining = country.queue[i].cost_ic_days - country.queue[i].progress_ic_days;
                if budget >= remaining {
                    budget -= remaining;
                    let done = country.queue.remove(i);
                    let item_id = done.item_id.clone();
                    *country.completed_items.entry(done.item_id).or_default() += 1;
                    if let Some(bldg) = done.adds_building {
                        if let Some(pid) = done.target_province {
                            building_upgrades.push((pid, bldg));
                        }
                    } else if done.adds_province_ic > 0 {
                        if let Some(pid) = done.target_province {
                            building_upgrades.push((pid, BuildingKind::Factory));
                        }
                    } else if hoc_data::air::AirWingKind::from_production_item(&item_id).is_some() {
                        self.pending_air_spawns
                            .push((tag.clone(), item_id, done.target_province));
                    } else if hoc_data::naval::ShipKind::from_production_item(&item_id).is_some() {
                        self.pending_naval_spawns.push((
                            tag.clone(),
                            item_id,
                            done.target_province,
                        ));
                    } else {
                        spawned_units.push((tag.clone(), item_id, done.target_province));
                    }
                } else {
                    country.queue[i].progress_ic_days += budget;
                    budget = SimFixed::ZERO;
                    i += 1;
                }
            }

            let prev = prev_stockpiles.get(tag).copied().unwrap_or_default();
            country.daily_delta = country.stockpile.sub(&prev);
        }

        // Apply completed provincial buildings outside country borrow.
        for (pid, bldg) in building_upgrades {
            if let Some(prov) = self.provinces.get_mut(&pid) {
                match bldg {
                    BuildingKind::Factory => {
                        prov.base_ic = prov.base_ic.saturating_add(1);
                    }
                    BuildingKind::Infrastructure => {
                        prov.infra_level = prov
                            .infra_level
                            .saturating_add(1)
                            .min(BuildingKind::Infrastructure.max_level());
                    }
                    BuildingKind::LandFort => {
                        prov.fort_level = prov
                            .fort_level
                            .saturating_add(1)
                            .min(BuildingKind::LandFort.max_level());
                    }
                    BuildingKind::Port => {
                        prov.port_level = prov
                            .port_level
                            .saturating_add(1)
                            .min(BuildingKind::Port.max_level());
                        self.pending_port_recompute = true;
                    }
                    BuildingKind::AntiAir => {
                        prov.aa_level = prov
                            .aa_level
                            .saturating_add(1)
                            .min(BuildingKind::AntiAir.max_level());
                    }
                }
            }
        }
        self.pending_spawns.extend(spawned_units);

        self.days_simulated += 1;
    }
}

/// Deterministic baseline province economy generator until full historical province overrides exist.
fn derive_province_econ(
    prov_id: u32,
    terrain: TerrainType,
    is_capital: bool,
    is_coastal: bool,
    victory_points: u16,
    is_major: bool,
) -> (u64, u16, Stockpile) {
    let hash = prov_id.wrapping_mul(2_654_435_761) >> 20; // 0..4095
    let pop_k = match terrain {
        TerrainType::Urban => 650 + u64::from(hash % 800),
        TerrainType::Plains => 140 + u64::from(hash % 240),
        TerrainType::Hills => 90 + u64::from(hash % 160),
        TerrainType::Forest => 75 + u64::from(hash % 130),
        TerrainType::Marsh => 40 + u64::from(hash % 70),
        TerrainType::Mountain => 35 + u64::from(hash % 65),
        TerrainType::Desert => 15 + u64::from(hash % 40),
        TerrainType::Ocean => 0,
    };

    let mut base_ic: u16 = 0;
    if is_capital {
        base_ic = if is_major { 8 } else { 3 };
    } else if victory_points >= 5 {
        base_ic = 2;
    } else if is_major && ((is_coastal && hash.is_multiple_of(7)) || hash.is_multiple_of(29)) {
        base_ic = 1;
    }

    let mut energy = SimFixed::ZERO;
    let mut metal = SimFixed::ZERO;
    let mut rares = SimFixed::ZERO;
    let mut oil = SimFixed::ZERO;

    match terrain {
        TerrainType::Hills | TerrainType::Mountain => {
            if hash.is_multiple_of(5) {
                metal = SimFixed::from_num(1 + (hash % 3));
            }
            if hash.is_multiple_of(9) {
                energy = SimFixed::from_num(1 + (hash % 2));
            }
        }
        TerrainType::Desert => {
            if hash.is_multiple_of(14) {
                oil = SimFixed::from_num(2 + (hash % 4));
            }
        }
        TerrainType::Forest => {
            if hash.is_multiple_of(8) {
                rares = SimFixed::from_num(1 + (hash % 2));
            }
            if hash.is_multiple_of(10) {
                energy = SimFixed::from_num(1);
            }
        }
        TerrainType::Plains => {
            if hash.is_multiple_of(11) {
                energy = SimFixed::from_num(1 + (hash % 2));
            }
            if hash.is_multiple_of(24) {
                oil = SimFixed::from_num(1);
            }
        }
        TerrainType::Urban => {
            energy = SimFixed::from_num(2);
            metal = SimFixed::from_num(1);
        }
        TerrainType::Marsh => {
            if hash.is_multiple_of(12) {
                rares = SimFixed::from_num(1);
            }
        }
        TerrainType::Ocean => {}
    }

    (
        pop_k,
        base_ic,
        Stockpile {
            energy,
            metal,
            rares,
            oil,
            supplies: SimFixed::ZERO,
        },
    )
}

/// Fixed-order ECS system running once per game day at `00:00`.
pub fn daily_economy_system(
    clock: Res<SimClock>,
    tech: Res<crate::tech::TechState>,
    mut economy: ResMut<EconomyState>,
) {
    if clock.date.hour == 0 {
        let mods = tech.all_modifiers();
        economy.step_day_with_mods(&mods);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_world_and_cfg() -> (WorldMapData, EconomyConfig) {
        let map = WorldMapData::from_ron_str(include_str!("../../../assets/map/world_map.ron"))
            .expect("valid world map");
        let cfg =
            EconomyConfig::from_ron_str(include_str!("../../../assets/data/economy_config.ron"))
                .expect("valid economy config");
        (map, cfg)
    }

    #[test]
    fn initializes_majors_man_and_men() {
        let (map, cfg) = test_world_and_cfg();
        let econ = EconomyState::initialize_from_map(&map, &cfg);
        for tag in [
            "GER", "SOV", "ENG", "FRA", "ITA", "USA", "JAP", "MAN", "MEN",
        ] {
            let c = econ.countries.get(tag).expect("country econ must exist");
            assert!(c.base_ic > SimFixed::ZERO, "{tag} must have positive IC");
        }
    }

    #[test]
    fn completes_factory_and_increases_province_ic() {
        let (map, cfg) = test_world_and_cfg();
        let mut econ = EconomyState::initialize_from_map(&map, &cfg);
        let ger_cap = map
            .countries
            .iter()
            .find(|c| c.tag == "GER")
            .and_then(|c| c.capital_province)
            .expect("GER capital");
        let before_ic = econ.provinces[&ger_cap].base_ic;

        econ.enqueue_production("GER", "factory", Some(ger_cap))
            .expect("enqueue factory");
        for _ in 0..90 {
            econ.step_day();
        }
        let ger = &econ.countries["GER"];
        assert_eq!(ger.completed_items.get("factory").copied().unwrap_or(0), 1);
        assert_eq!(econ.provinces[&ger_cap].base_ic, before_ic + 1);
    }

    #[test]
    fn executes_bilateral_trade_deal_deterministically() {
        let (map, cfg) = test_world_and_cfg();
        let mut econ = EconomyState::initialize_from_map(&map, &cfg);
        let sov_oil_before = econ.countries["SOV"].stockpile.oil;
        let ger_oil_before = econ.countries["GER"].stockpile.oil;

        let deal_id = econ
            .create_trade(
                "SOV",
                "GER",
                ResourceKind::Oil,
                10,
                ResourceKind::Energy,
                15,
            )
            .expect("trade created");
        econ.step_day();
        assert!(econ.countries["GER"].stockpile.oil > ger_oil_before);
        assert!(econ.countries["SOV"].stockpile.oil < sov_oil_before + SimFixed::from_num(500));
        assert!(econ.cancel_trade(deal_id));
    }

    #[test]
    fn consumer_goods_shortage_lowers_satisfaction() {
        let (map, cfg) = test_world_and_cfg();
        let mut econ = EconomyState::initialize_from_map(&map, &cfg);
        let sat_start = econ.countries["GER"].avg_satisfaction();
        econ.countries
            .get_mut("GER")
            .expect("GER")
            .set_ic_shares(0, 80, 20);
        for _ in 0..10 {
            econ.step_day();
        }
        assert!(econ.countries["GER"].avg_satisfaction() < sat_start);
    }
}
