use maelstrom_core::combat_round::{
    resolve_round, Combatant, PlayerAction, RoundEffect, RoundRemainder, RoundState,
};
use maelstrom_w101::{combat_coach::*, combat_turn_evaluator::*};
use serde_json::Value;
use std::{env, fs};
fn roll(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e3779b97f4a7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    x ^ (x >> 31)
}
fn n(v: &Value) -> u32 {
    v.as_u64().unwrap() as u32
}
fn school(v: &Value) -> MagicSchool {
    serde_json::from_value(v.clone()).unwrap()
}
#[derive(Clone)]
struct Spell {
    c: CombatCardCandidate,
    dot: u32,
    hot: u32,
    aoe: bool,
    enabled: bool,
}
struct Pack {
    v: Value,
    cards: Vec<Spell>,
}
impl Pack {
    fn load(path: &str) -> Self {
        let v: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        let cards = v["cards"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| {
                let effects = c["effects"].as_array().unwrap();
                let amount = |kind| {
                    effects
                        .iter()
                        .find(|e| n(&e["kind"]) == kind)
                        .map_or(0, |e| n(&e["amount"]))
                };
                let aoe = effects.iter().any(|e| n(&e["target"]) == 5);
                let typ = if amount(52) > 0 {
                    SpellCardType::EnchantDamage
                } else if amount(28) > 0 {
                    SpellCardType::BladeSelf
                } else if aoe {
                    SpellCardType::DamageAoE
                } else if amount(1) > 0 {
                    SpellCardType::DamageSingle
                } else {
                    SpellCardType::HealSelf
                };
                let mut m = CombatCardCandidate::new(
                    0,
                    c["name"].as_str().unwrap(),
                    school(&c["school"]),
                    n(&c["cost"]),
                    typ,
                );
                m.base_damage = amount(1) as f64;
                m.heal_amount = amount(3) as f64;
                m.buff_percentage = amount(28) as f64 / 100.;
                let (d, h) = (amount(76), amount(77));
                if d > 0 {
                    m.periodic_damage = Some(PeriodicEffect {
                        total: d,
                        rounds: 3,
                    });
                }
                if h > 0 {
                    m.periodic_self_heal = Some(PeriodicEffect {
                        total: h,
                        rounds: 3,
                    });
                }
                Spell {
                    c: m,
                    dot: d,
                    hot: h,
                    aoe,
                    enabled: !effects.is_empty()
                        && amount(52) == 0
                        && effects.iter().all(|e| {
                            matches!(
                                (n(&e["kind"]), n(&e["target"]), n(&e["turns"])),
                                (1, 5 | 8, 0)
                                    | (3, 11, 0)
                                    | (28, 9, 0)
                                    | (76, 5 | 8, 3)
                                    | (77, 11, 3)
                            )
                        }),
                }
            })
            .collect();
        Self { v, cards }
    }
}
#[derive(Clone)]
struct Enemy {
    id: String,
    hp: u32,
    max: u32,
    hit: u32,
    school: MagicSchool,
}
#[derive(Clone)]
struct Battle {
    seed: u64,
    school: MagicSchool,
    gear: f64,
    hp: u32,
    max: u32,
    pips: CombatPips,
    blade: bool,
    enemies: Vec<Enemy>,
    hand: Vec<(usize, u64)>,
    deck: Vec<(usize, u64)>,
    ticks: Vec<(usize, u32, u32)>,
    round: u32,
}
fn deal(p: &Pack, seed: u64, cal: bool) -> Battle {
    let rand = |k| roll(seed ^ roll(k));
    let profiles = p.v["profiles"].as_array().unwrap();
    let pr = &profiles[if cal {
        0
    } else {
        rand(1) as usize % profiles.len()
    }];
    let pools = p.v["enemyPools"].as_array().unwrap();
    let count = if cal { 2 } else { 1 + rand(3) as usize % 3 };
    let enemies = (0..count)
        .map(|i| {
            let e = &pools[rand(10 + i as u64) as usize % pools.len()];
            let h = if cal {
                n(&p.v["twofaceHp"][i])
            } else {
                n(&e["hp"]) + (rand(20 + i as u64) % 551) as u32
            };
            Enemy {
                id: format!("foe-{i}"),
                hp: h,
                max: h,
                hit: n(&e["hit"]),
                school: if cal {
                    MagicSchool::Life
                } else {
                    school(&e["school"])
                },
            }
        })
        .collect();
    let pool = pr["pool"].as_array().unwrap();
    let mut deck: Vec<_> = (0..36)
        .map(|i| {
            let j = n(&pool[rand(100 + i) as usize % pool.len()]) as usize;
            (j, 100 + i)
        })
        .collect();
    let hand = if cal {
        p.v["startingHand"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| {
                let j = n(v) as usize;
                (j, n(&p.v["cards"][j]["instance"]) as u64)
            })
            .collect()
    } else {
        deck.split_off(29)
    };
    let max = n(&pr["hp"]);
    Battle {
        seed,
        school: school(&pr["school"]),
        gear: pr["gear"].as_f64().unwrap(),
        hp: if cal {
            max
        } else {
            max * (35 + (rand(5) % 66) as u32) / 100
        },
        max,
        pips: CombatPips::new(
            if cal { 1 } else { (rand(7) % 4) as u32 },
            if cal { 2 } else { (rand(8) % 3) as u32 },
            0,
        ),
        blade: false,
        enemies,
        hand,
        deck,
        ticks: vec![],
        round: 1,
    }
}
type Act = Option<(usize, usize)>; // hand slot and enemy index; self and area cards ignore index
impl Battle {
    fn legal(&self, p: &Pack) -> Vec<Act> {
        let mut a = vec![None];
        for (i, (j, _)) in self.hand.iter().enumerate() {
            let s = &p.cards[*j];
            if !s.enabled || !self.pips.can_afford(&s.c, self.school) {
                continue;
            }
            if !s.aoe && s.c.base_damage > 0. {
                for (k, e) in self.enemies.iter().enumerate() {
                    if e.hp > 0 {
                        a.push(Some((i, k)))
                    }
                }
            } else {
                a.push(Some((i, 0)))
            }
        }
        a
    }
    fn baseline(&self, p: &Pack) -> Act {
        let member = |id: &str, seat, sc, h: u32, m: u32| {
            let mut model = CombatantState::new(seat, id, sc, m as f64);
            model.current_health = h as f64;
            model.is_alive = h > 0;
            CombatCoachParticipant {
                subject_id: id.into(),
                model,
            }
        };
        let mut player = member("wizard", 4, self.school, self.hp, self.max);
        if self.blade {
            player.model.blades.push(0.35);
        }
        let hand = self
            .hand
            .iter()
            .enumerate()
            .map(|(i, (j, id))| {
                let s = &p.cards[*j];
                let mut model = s.c.clone();
                model.slot_index = i;
                CombatCoachCard {
                    subject_id: id.to_string(),
                    enabled: s.enabled && self.pips.can_afford(&model, self.school),
                    model,
                }
            })
            .collect();
        let snap = CombatCoachSnapshot {
            context: CombatCoachContext {
                snapshot_id: format!("{}-{}", self.seed, self.round),
                wizard_id: "wizard".into(),
                encounter_id: self.seed.to_string(),
                round: Some(self.round),
                observed_ms: 1,
            },
            planning: true,
            card_selected: false,
            player,
            enemies: self
                .enemies
                .iter()
                .enumerate()
                .filter(|(_, e)| e.hp > 0)
                .map(|(i, e)| member(&e.id, i, e.school, e.hp, e.max))
                .collect(),
            hand,
            pips: self.pips,
        };
        let sug = suggest_card(&CombatTurnEvaluator::new(self.school, self.gear), &snap, 1)?;
        let i = self
            .hand
            .iter()
            .position(|(_, id)| id.to_string() == sug.card_subject_id)
            .unwrap();
        let k = match sug.target {
            CombatCoachTarget::Enemy(id) => self.enemies.iter().position(|e| e.id == id).unwrap(),
            _ => 0,
        };
        Some((i, k))
    }
    fn mult(&self, sc: MagicSchool) -> f64 {
        (if sc == self.school {
            1. + self.gear
        } else {
            1.
        }) * (if self.blade && sc == MagicSchool::Fire {
            1.35
        } else {
            1.
        })
    }
    fn score(&self, p: &Pack, a: Act, w: &[f64; 5]) -> f64 {
        let Some((i, k)) = a else { return w[4] };
        let s = &p.cards[self.hand[i].0];
        let m = &s.c;
        let mut value = 0.;
        for (j, e) in self.enemies.iter().enumerate() {
            if e.hp == 0 || (!s.aoe && j != k) {
                continue;
            }
            let direct = m.base_damage * self.mult(m.school);
            let total = direct + w[3] * s.dot as f64 * self.mult(m.school);
            value += total.min(e.hp as f64);
            if direct >= e.hp as f64 {
                value += w[1] * e.hit as f64
            }
        }
        let missing = (self.max - self.hp) as f64;
        value += w[0]
            * (m.heal_amount + s.hot as f64 * w[3]).min(missing)
            * (1. - self.hp as f64 / self.max as f64);
        if m.buff_percentage > 0. && !self.blade {
            value += w[2];
        }
        value -= (m.pip_cost as f64) * 30.;
        value
    }
    fn choose(&self, p: &Pack, w: &[f64; 5]) -> Act {
        self.legal(p)
            .into_iter()
            .max_by(|a, b| self.score(p, *a, w).total_cmp(&self.score(p, *b, w)))
            .unwrap()
    }
    fn advance(&mut self, p: &Pack, a: Act) {
        let mut effects = vec![];
        let mut add = vec![];
        let ids: Vec<_> = std::iter::once("wizard".to_string())
            .chain(self.enemies.iter().map(|e| e.id.clone()))
            .collect();
        if let Some((i, k)) = a {
            let (j, _) = self.hand.remove(i);
            let s = &p.cards[j];
            let m = &s.c;
            let mut cost = m.pip_cost;
            // Spend ordinary pips first except when an on-school pair covers two points.
            while cost > 0 {
                if self.pips.power_pips > 0
                    && (self.pips.regular_pips == 0 || (cost >= 2 && m.school == self.school))
                {
                    self.pips.power_pips -= 1;
                    cost = cost.saturating_sub(if m.school == self.school { 2 } else { 1 })
                } else {
                    self.pips.regular_pips -= 1;
                    cost -= 1
                }
            }
            let mult = self.mult(m.school);
            if m.base_damage > 0. {
                for (n, e) in self.enemies.iter().enumerate() {
                    if e.hp > 0 && (s.aoe || k == n) {
                        effects.push(RoundEffect::Damage {
                            target: &ids[n + 1],
                            amount: (m.base_damage * mult).round() as u32,
                        });
                        if s.dot > 0 {
                            add.push((n + 1, (s.dot as f64 * mult).round() as u32, 3));
                        }
                    }
                }
                if m.school == MagicSchool::Fire {
                    self.blade = false
                }
            }
            if m.heal_amount > 0. {
                effects.push(RoundEffect::Heal {
                    target: &ids[0],
                    amount: m.heal_amount as u32,
                    maximum: self.max,
                });
            }
            if s.hot > 0 {
                add.push((0, s.hot, 3));
            }
            if m.buff_percentage > 0. {
                self.blade = true;
            }
        }
        for (who, amt, left) in &mut self.ticks {
            let tick = *amt / *left;
            *amt -= tick;
            *left -= 1;
            if *who == 0 {
                effects.push(RoundEffect::Heal {
                    target: &ids[0],
                    amount: tick,
                    maximum: self.max,
                })
            } else {
                effects.push(RoundEffect::Damage {
                    target: &ids[*who],
                    amount: tick,
                })
            }
        }
        self.ticks.retain(|t| t.2 > 0);
        self.ticks.extend(add);
        let start = RoundState {
            round: self.round,
            combatants: ids
                .iter()
                .enumerate()
                .map(|(i, id)| Combatant {
                    id: id.clone(),
                    health: Some(if i == 0 {
                        self.hp
                    } else {
                        self.enemies[i - 1].hp
                    }),
                })
                .collect(),
            scheduled: vec![],
        };
        let act = if effects.is_empty() {
            PlayerAction::Pass
        } else {
            PlayerAction::Effects(&effects)
        };
        let interim = resolve_round(&start, "wizard", act, RoundRemainder::Unknown)
            .unwrap()
            .state;
        let mut incoming = 0;
        for (i, e) in self.enemies.iter_mut().enumerate() {
            e.hp = interim.combatants[i + 1].health.unwrap();
            if e.hp > 0 {
                incoming += e.hit
                    * (80
                        + (roll(self.seed ^ roll(500 + self.round as u64 * 4 + i as u64)) % 41)
                            as u32)
                    / 100;
            }
        }
        self.hp = resolve_round(
            &interim,
            "wizard",
            PlayerAction::Pass,
            RoundRemainder::Supplied(&[RoundEffect::Damage {
                target: "wizard",
                amount: incoming,
            }]),
        )
        .unwrap()
        .state
        .combatants[0]
            .health
            .unwrap();
        if self.pips.regular_pips + self.pips.power_pips < 7 {
            if roll(self.seed ^ roll(900 + self.round as u64)) % 2 == 0 {
                self.pips.power_pips += 1
            } else {
                self.pips.regular_pips += 1
            }
        }
        if self.hand.len() < 7 {
            if let Some(next) = self.deck.pop() {
                self.hand.push(next)
            }
        }
        self.round += 1;
    }
}
fn fight(p: &Pack, seed: u64, w: Option<&[f64; 5]>, cal: bool) -> (bool, u32, u32) {
    let mut b = deal(p, seed, cal);
    while b.hp > 0 && b.enemies.iter().any(|e| e.hp > 0) {
        assert!(b.round < 500);
        let a = if let Some(w) = w {
            b.choose(p, w)
        } else {
            b.baseline(p)
        };
        b.advance(p, a)
    }
    (b.hp > 0, b.round - 1, b.hp)
}
fn main() {
    let args = env::args().collect::<Vec<_>>();
    let p = Pack::load(args.get(2).map_or("sampler-pack.json", String::as_str));
    if args.get(1).map(String::as_str) == Some("train") {
        let mut best = (0, 0i64);
        let mut weights = [0.; 5];
        for i in 0u64..64 {
            let v = |k: u64| ((roll(i * 5 + k) % 1000) as f64) / 1000.;
            let w = [v(0) * 6., v(1) * 6., v(2) * 650., v(3), v(4) * 180. - 40.];
            let mut score = (0, 0i64);
            for seed in 0..128 {
                let (win, r, h) = fight(&p, seed, Some(&w), seed < 8);
                score.0 += u32::from(win);
                score.1 += h as i64 - 10 * r as i64;
            }
            if score > best {
                best = score;
                weights = w;
            }
        }
        fs::write("frozen.json", serde_json::to_vec(&weights).unwrap()).unwrap();
        println!("64 candidates x 128 calibration battles; winning checkpoint {weights:?} calibration {best:?}");
        return;
    }
    let w: [f64; 5] = serde_json::from_slice(&fs::read("frozen.json").unwrap()).unwrap();
    let b = deal(&p, 0, true);
    println!(
        "Twoface setup hand {:?}, candidate {:?}, baseline {:?} (slot,enemy)",
        b.hand,
        b.choose(&p, &w),
        b.baseline(&p)
    );
    let mut low = b.clone();
    low.hp = 755;
    println!(
        "Twoface low-health candidate {:?} baseline {:?}",
        low.choose(&p, &w),
        low.baseline(&p)
    );
    let mut csv = String::from(
        "seed,school,enemies,candidate_win,current_win,candidate_rounds,current_rounds\n",
    );
    let mut pairs = [0; 4];
    let start: u64 = args.get(3).map_or(10000, |s| s.parse().unwrap());
    let count: u64 = args.get(4).map_or(512, |s| s.parse().unwrap());
    assert!(count <= 100000);
    for seed in start..start + count {
        let b = deal(&p, seed, false);
        let a = fight(&p, seed, Some(&w), false);
        let c = fight(&p, seed, None, false);
        let bucket = a.0 as usize * 2 + c.0 as usize;
        if pairs[bucket] == 0 && a.0 != c.0 {
            let mut position = b.clone();
            while position.hp > 0 && position.enemies.iter().any(|e| e.hp > 0) {
                let mine = position.choose(&p, &w);
                let old = position.baseline(&p);
                let describe = |act: Act| {
                    act.map_or("Pass".into(), |(i, k)| {
                        format!("{} (index {})", p.cards[position.hand[i].0].c.name, k)
                    })
                };
                if describe(mine) != describe(old) {
                    println!("seed {seed} {:?} enemies={} first difference round {} health {} pips {:?}: candidate {} vs current {}; wins {} vs {}",position.school,position.enemies.len(),position.round,position.hp,position.pips,describe(mine),describe(old),a.0,c.0);
                    break;
                }
                position.advance(&p, mine);
            }
        }
        pairs[bucket] += 1;
        csv.push_str(&format!(
            "{seed},{:?},{},{},{},{},{}\n",
            b.school,
            b.enemies.len(),
            a.0,
            c.0,
            a.1,
            c.1
        ));
    }
    fs::write("paired.csv", csv).unwrap();
    println!("both lose, baseline only, candidate only, both win: {pairs:?}");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn calibration_preserves_instances_and_withholds_unmodeled_enchant() {
        let p = Pack::load("sampler-pack.json");
        let b = deal(&p, 0, true);
        assert_eq!(
            b.hand.iter().map(|c| c.1).collect::<Vec<_>>(),
            vec![6083483, 6083521, 6083461, 6083502, 6083511, 6083518]
        );
        assert!(b.legal(&p).iter().all(|a| !matches!(a, Some((2 | 4, _)))));
        assert!(b.legal(&p).contains(&Some((3, 1))));
    }
    #[test]
    fn paired_deals_repeat_and_target_only_living_foes() {
        let p = Pack::load("sampler-pack.json");
        let mut a = deal(&p, 10004, false);
        let b = deal(&p, 10004, false);
        assert_eq!(a.hand, b.hand);
        assert_eq!(a.deck, b.deck);
        a.enemies[0].hp = 0;
        for (slot, target) in a.legal(&p).into_iter().flatten() {
            let c = &p.cards[a.hand[slot].0];
            if c.c.base_damage > 0. && !c.aoe {
                assert_ne!(target, 0);
            }
        }
    }
}
