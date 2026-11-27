use serde_json::Value;

fn num(v: Option<&Value>) -> f64 {
    v.and_then(|x| x.as_f64()).unwrap_or(0.0)
}

fn rules_get<'a>(rules: &'a Value, key: &str) -> Option<&'a Value> {
    rules.get(key)
}

/// Points for one player's match performance.
/// stats keys: minutes, goals, assists, yellow, red, clean_sheet, saves,
/// penalty_saves, penalty_missed, own_goals, conceded
/// Returns (total, breakdown).
pub fn compute_player_points(stats: &Value, position: &str, rules: &Value) -> (f64, Value) {
    let s = |k: &str| num(stats.get(k));
    let mins = s("minutes");
    let goals = s("goals");
    let assists = s("assists");
    let yellow = s("yellow");
    let red = s("red");
    let conceded = s("conceded");
    let saves = s("saves");
    let pen_saves = s("penalty_saves");
    let pen_miss = s("penalty_missed");
    let own_goals = s("own_goals");
    let clean_sheet = stats.get("clean_sheet").and_then(|v| v.as_bool()).unwrap_or(false);

    let mut breakdown = serde_json::Map::new();
    let mut pts = 0.0;
    let mut add = |k: &str, v: f64, breakdown: &mut serde_json::Map<String, Value>, pts: &mut f64| {
        breakdown.insert(k.to_string(), serde_json::json!(v));
        *pts += v;
    };

    if mins > 0.0 {
        let v = if mins >= 60.0 {
            num(rules_get(rules, "appear_60_plus"))
        } else {
            num(rules_get(rules, "appear_under_60"))
        };
        add("appearance", v, &mut breakdown, &mut pts);
    }
    if goals > 0.0 {
        let per = rules_get(rules, "goal").and_then(|g| g.get(position)).and_then(|v| v.as_f64()).unwrap_or(5.0);
        add("goals", goals * per, &mut breakdown, &mut pts);
    }
    if assists > 0.0 {
        add("assists", assists * num(rules_get(rules, "assist")), &mut breakdown, &mut pts);
    }
    if clean_sheet {
        let per = rules_get(rules, "clean_sheet").and_then(|g| g.get(position)).and_then(|v| v.as_f64()).unwrap_or(0.0);
        add("clean_sheet", per, &mut breakdown, &mut pts);
    }
    let spp = num(rules_get(rules, "saves_per_point"));
    if saves > 0.0 && spp > 0.0 {
        add("saves", (saves / spp).floor(), &mut breakdown, &mut pts);
    }
    if pen_saves > 0.0 {
        add("penalty_saves", pen_saves * num(rules_get(rules, "penalty_save")), &mut breakdown, &mut pts);
    }
    if pen_miss > 0.0 {
        add("penalty_missed", pen_miss * num(rules_get(rules, "penalty_miss")), &mut breakdown, &mut pts);
    }
    if yellow > 0.0 {
        add("yellow", yellow * num(rules_get(rules, "yellow")), &mut breakdown, &mut pts);
    }
    if red > 0.0 {
        add("red", red * num(rules_get(rules, "red")), &mut breakdown, &mut pts);
    }
    if own_goals > 0.0 {
        add("own_goals", own_goals * num(rules_get(rules, "own_goal")), &mut breakdown, &mut pts);
    }
    let conceded_positions: Vec<String> = rules_get(rules, "conceded_positions")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
        .unwrap_or_else(|| vec!["G".into(), "D".into()]);
    let cpp = num(rules_get(rules, "conceded_per_point"));
    if conceded > 0.0 && conceded_positions.iter().any(|p| p == position) && cpp > 0.0 {
        add("conceded", -(conceded / cpp).floor(), &mut breakdown, &mut pts);
    }
    (pts, Value::Object(breakdown))
}

#[derive(Clone)]
pub struct LineupEntry {
    pub player_id: i64,
    pub position: String,
    pub slot: String,        // position or "bench"
    pub bench_order: Option<i32>,
    pub is_captain: bool,
    pub is_vc: bool,
    pub stats: Option<Value>,
}

fn played(e: &LineupEntry) -> bool {
    let Some(st) = &e.stats else { return false };
    num(st.get("minutes")) > 0.0 || num(st.get("goals")) > 0.0 || num(st.get("assists")) > 0.0
}

/// Gameweek points for a full lineup. Returns (total, rows, captain_id).
pub fn compute_gameweek_points(lineup: &[LineupEntry], rules: &Value) -> (f64, Vec<Value>, Option<i64>) {
    let starter_ids: std::collections::HashSet<i64> = lineup
        .iter().filter(|l| l.slot != "bench").map(|l| l.player_id).collect();

    let mut starters: Vec<&LineupEntry> = lineup.iter().filter(|l| starter_ids.contains(&l.player_id)).collect();
    starters.sort_by(|a, b| played(b).cmp(&played(a)));
    let mut bench: Vec<&LineupEntry> = lineup.iter().filter(|l| !starter_ids.contains(&l.player_id)).collect();
    bench.sort_by_key(|b| b.bench_order.unwrap_or(99));

    // player_id -> (entry clone, is_auto)
    let mut effective: std::collections::HashMap<i64, (LineupEntry, bool)> = std::collections::HashMap::new();
    let mut used_bench: std::collections::HashSet<i64> = std::collections::HashSet::new();

    for s in &starters {
        if played(s) {
            effective.insert(s.player_id, ((*s).clone(), false));
        }
    }
    let empty_slots: Vec<&LineupEntry> = starters.iter().copied().filter(|s| !played(s)).collect();
    for slot in empty_slots {
        let candidates: Vec<&&LineupEntry> = bench.iter()
            .filter(|b| !used_bench.contains(&b.player_id) && played(b)
                && (if slot.position == "G" { b.position == "G" } else { b.position != "G" }))
            .collect();
        // Prefer same position, else any outfield (GK only for GK).
        let sub = candidates.iter().find(|b| b.position == slot.position)
            .or_else(|| candidates.first());
        let Some(sub) = sub else { continue };
        used_bench.insert(sub.player_id);
        let mut entry = (**sub).clone();
        entry.slot = slot.slot.clone();
        effective.insert(sub.player_id, (entry, true));
    }

    let cap = lineup.iter().find(|l| l.is_captain);
    let vc = lineup.iter().find(|l| l.is_vc);
    let mut captain_id: Option<i64> = None;
    if let Some(c) = cap {
        if effective.contains_key(&c.player_id) { captain_id = Some(c.player_id); }
    }
    if captain_id.is_none() {
        if let Some(v) = vc {
            if effective.contains_key(&v.player_id) { captain_id = Some(v.player_id); }
        }
    }

    let mult = num(rules_get(rules, "captain_multiplier"));
    let mut total = 0.0;
    let mut rows = Vec::new();
    for (pid, (entry, is_auto)) in &effective {
        let stats = entry.stats.clone().unwrap_or_else(|| serde_json::json!({}));
        let (points, breakdown) = compute_player_points(&stats, &entry.position, rules);
        let is_cap = Some(*pid) == captain_id;
        let final_pts = if is_cap { points * if mult > 0.0 { mult } else { 2.0 } } else { points };
        total += final_pts;
        rows.push(serde_json::json!({
            "player_id": pid, "position": entry.position, "points": final_pts,
            "raw_points": points, "is_captain": is_cap, "auto_subbed": is_auto,
            "breakdown": breakdown,
        }));
    }
    (total, rows, captain_id)
}
