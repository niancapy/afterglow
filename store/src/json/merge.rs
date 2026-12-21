use super::*;
use serde_json::json;

type Rows = BTreeMap<String, Value>;

fn three_way(before: Option<&Value>, local: &Value, remote: &Value) -> Option<Value> {
    if local == remote || before == Some(remote) {
        Some(local.clone())
    } else if before == Some(local) {
        Some(remote.clone())
    } else {
        None
    }
}

fn text(value: &Value) -> String {
    match value {
        Value::Null => "无".into(),
        Value::String(value) => value.clone(),
        other => other.to_string(),
    }
}

struct Decisions<'a> {
    work: &'a str,
    local: WorkSummary,
    remote: WorkSummary,
    choices: &'a BTreeMap<String, Side>,
    conflicts: &'a mut Vec<Conflict>,
}

impl Decisions<'_> {
    fn remote(&mut self, path: &[&str], label: &str, left: String, right: String) -> bool {
        let key = json!([self.work, path]).to_string();
        match self.choices.get(&key) {
            Some(Side::Remote) => true,
            Some(Side::Local) => false,
            None => {
                self.conflicts.push(Conflict {
                    key,
                    label: label.into(),
                    local_value: left,
                    remote_value: right,
                    local: Some(self.local.clone()),
                    remote: Some(self.remote.clone()),
                });
                false
            }
        }
    }
}

fn indexed(doc: &Value, table: &str, id: &str) -> Rows {
    doc[table]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| {
            let mut record = row.clone();
            record.as_object_mut().unwrap().remove("event_order");
            (text(&row[id]), record)
        })
        .collect()
}

fn keys<'a>(left: &'a Rows, right: &'a Rows) -> BTreeSet<&'a String> {
    left.keys().chain(right.keys()).collect()
}

fn joined_row(base: &Rows, local: &Rows, remote: &Rows, key: &str) -> Option<Value> {
    let before = base.get(key);
    let left = local.get(key).unwrap_or(&Value::Null);
    let right = remote.get(key).unwrap_or(&Value::Null);
    three_way(before, left, right).or_else(|| {
        if before.is_none() && left.is_null() {
            Some(right.clone())
        } else if before.is_none() && right.is_null() {
            Some(left.clone())
        } else {
            None
        }
    })
}

fn event_date(event: &Value) -> String {
    match event["time_precision"].as_str() {
        Some("date") => format!("{}（仅日期）", text(&event["occurred_on"])),
        Some("instant") => {
            let millis = event["occurred_at_ms"].as_i64().unwrap();
            match jiff::Timestamp::from_millisecond(millis) {
                Ok(timestamp) => format!(
                    "{}（确切时刻）",
                    timestamp
                        .to_zoned(jiff::tz::TimeZone::get("Asia/Shanghai").unwrap())
                        .strftime("%Y-%m-%d %H:%M:%S%.3f")
                ),
                Err(_) => format!("{millis}（UTC 毫秒）"),
            }
        }
        _ => "未知时间".into(),
    }
}

fn align_round_ids(docs: &mut [Value]) -> Result<()> {
    let ids: BTreeSet<_> = docs
        .iter()
        .map(start_ids)
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .flat_map(|items| items.into_keys())
        .collect();
    let ids: BTreeMap<_, _> = ids.into_iter().zip(1i64..).collect();
    for doc in docs {
        let mapping = start_ids(doc)?
            .into_iter()
            .map(|(start, old)| (old, ids[&start]))
            .collect();
        remap(doc, 1, &mapping)?;
        sort_game_rounds(doc);
    }
    Ok(())
}

fn ordered_events(events: &Rows, sources: &[&Value]) -> Result<Vec<Value>> {
    let mut next: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let mut degree: BTreeMap<&str, usize> = events.keys().map(|id| (id.as_str(), 0)).collect();
    for doc in sources {
        let mut previous = None;
        for row in records(doc, "events")? {
            let id = row["event_id"].as_str().ok_or("活动缺少标识")?;
            if !events.contains_key(id) {
                continue;
            }
            if let Some(prior) = previous {
                if next.entry(prior).or_default().insert(id) {
                    *degree.get_mut(id).unwrap() += 1;
                }
            }
            previous = Some(id);
        }
    }
    let priority = |id| {
        let row: &Value = &events[id];
        let time = row["occurred_at_ms"]
            .as_i64()
            .or_else(|| {
                row["occurred_on"]
                    .as_str()?
                    .parse::<jiff::civil::Date>()
                    .ok()?
                    .at(0, 0, 0, 0)
                    .to_zoned(jiff::tz::TimeZone::get("Asia/Shanghai").ok()?)
                    .ok()
                    .map(|date| date.timestamp().as_millisecond())
            })
            .unwrap_or(row["submitted_at_ms"].as_i64().unwrap());
        (time, row["position_scaled"].as_i64(), id)
    };
    let mut available: BTreeSet<_> = degree
        .iter()
        .filter(|(_, count)| **count == 0)
        .map(|(&id, _)| priority(id))
        .collect();
    let mut result = Vec::new();
    while let Some((_, _, id)) = available.pop_first() {
        let mut row = events[id].clone();
        row["event_order"] = (result.len() + 1).into();
        result.push(row);
        for &successor in next.get(id).into_iter().flatten() {
            let count = degree.get_mut(successor).unwrap();
            *count -= 1;
            if *count == 0 {
                available.insert(priority(successor));
            }
        }
    }
    if result.len() != events.len() {
        return Err("两端的活动先后顺序矛盾".into());
    }
    Ok(result)
}

fn order_history(doc: &mut Value, events: &Rows, sources: &[&Value]) -> Result<()> {
    let ordered = ordered_events(events, sources)?;
    let start_order: BTreeMap<_, _> = ordered
        .iter()
        .filter(|event| matches!(event["kind"].as_str(), Some("start" | "restart")))
        .enumerate()
        .map(|(index, event)| (event["round_id"].as_i64().unwrap(), index + 1))
        .collect();
    let rounds = doc["rounds"].as_array_mut().unwrap();
    for row in rounds.iter_mut() {
        row["round_order"] = (*start_order
            .get(&integer(row, "round_id")?)
            .ok_or("轮次缺少开始活动")?)
        .into();
    }
    rounds.sort_by_key(|row| row["round_order"].as_i64());
    doc["events"] = ordered.into();
    Ok(())
}

fn compatible_history(before: &Value, left: &Value, right: &Value) -> Result<Value> {
    let mut doc = left.clone();
    let mut events = Rows::new();
    for (table, id) in [("rounds", "round_id"), ("events", "event_id")] {
        let (mut base, mut local, mut remote) = (
            indexed(before, table, id),
            indexed(left, table, id),
            indexed(right, table, id),
        );
        if table == "rounds" {
            for rows in [&mut base, &mut local, &mut remote] {
                for row in rows.values_mut() {
                    row.as_object_mut().unwrap().remove("round_order");
                }
            }
        }
        let mut merged = Rows::new();
        for key in keys(&local, &remote) {
            let row = joined_row(&base, &local, &remote, key)
                .or_else(|| {
                    if table == "events" && !base.contains_key(key) {
                        let (first, second) = (local.get(key)?, remote.get(key)?);
                        if first["kind"] == "progress" && second["kind"] == "progress" {
                            let (finished, prior) = if first["completion_kind"].is_null() {
                                (second, first)
                            } else {
                                (first, second)
                            };
                            let mut stripped = finished.clone();
                            stripped["completion_kind"] = Value::Null;
                            stripped["retargeted_at_ms"] = Value::Null;
                            if &stripped == prior {
                                return Some(finished.clone());
                            }
                        }
                    }
                    if table == "rounds" && base.get(key).is_none() {
                        let (local, remote) = (local.get(key)?, remote.get(key)?);
                        return match (local["outcome"].as_str(), remote["outcome"].as_str()) {
                            (Some("open"), Some("completed")) => Some(remote.clone()),
                            (Some("completed"), Some("open")) => Some(local.clone()),
                            _ => None,
                        };
                    }
                    None
                })
                .ok_or("两端修改了同一轮次或活动")?;
            if !row.is_null() {
                merged.insert(key.clone(), row);
            }
        }
        if table == "rounds" {
            doc[table] = merged.into_values().collect::<Vec<_>>().into();
        } else {
            events = merged;
        }
    }
    let game = three_way(Some(&before["game"]), &left["game"], &right["game"])
        .ok_or("两端的游戏累计记录存在分歧")?;
    if game.is_null() {
        doc.as_object_mut().unwrap().remove("game");
        doc["format_version"] = 1.into();
    } else {
        doc["game"] = game;
        doc["format_version"] = 2.into();
    }
    order_history(&mut doc, &events, &[left, right])?;
    codec::validate_merge_history(&doc)?;
    Ok(doc)
}

fn history_choice(version: &Value, other: &Value) -> Result<Value> {
    let mut doc = version.clone();
    let mut events = indexed(version, "events", "event_id");
    let mut rounds = indexed(version, "rounds", "round_id");
    for round in records(other, "rounds")? {
        let round_key = text(&round["round_id"]);
        if rounds.contains_key(&round_key) {
            continue;
        }
        let mut candidate = doc.clone();
        candidate["rounds"]
            .as_array_mut()
            .unwrap()
            .push(round.clone());
        let mut candidate_events = events.clone();
        for event in records(other, "events")?
            .iter()
            .filter(|event| event["round_id"] == round["round_id"])
        {
            candidate_events.insert(text(&event["event_id"]), event.clone());
        }
        if order_history(&mut candidate, &candidate_events, &[version, other])
            .and_then(|()| codec::validate_merge_history(&candidate))
            .is_ok()
        {
            rounds.insert(round_key, round.clone());
            events = candidate_events;
            doc = candidate;
        }
    }
    for row in records(other, "events")? {
        let id = row["event_id"].as_str().unwrap();
        if !matches!(
            row["kind"].as_str(),
            Some("progress" | "resume" | "finish" | "archive" | "restore")
        ) || events.contains_key(id)
            || (!row["round_id"].is_null() && !rounds.contains_key(&text(&row["round_id"])))
        {
            continue;
        }
        events.insert(id.into(), row.clone());
        let mut trial = doc.clone();
        if order_history(&mut trial, &events, &[version, other])
            .and_then(|()| codec::validate_merge_history(&trial))
            .is_ok()
        {
            doc = trial;
        } else {
            events.remove(id);
        }
    }
    Ok(doc)
}

fn history_difference(doc: &Value, other: &Value, notes: &Rows) -> String {
    let mut details = Vec::new();
    for (table, id) in [("rounds", "round_id"), ("events", "event_id")] {
        let comparison = indexed(other, table, id);
        for (key, row) in indexed(doc, table, id) {
            if comparison.get(&key) == Some(&row) {
                continue;
            }
            if table == "rounds" {
                let outcome = match row["outcome"].as_str() {
                    Some("completed") => "已完成",
                    Some("stopped") => "已结束",
                    _ => "进行中",
                };
                let target = row["target_scaled"]
                    .as_i64()
                    .map(|scaled| {
                        format!(
                            "，目标 {}{}",
                            scaled as f64 / 10.0,
                            text(&row["unit_label"])
                        )
                    })
                    .unwrap_or_default();
                details.push(format!("第 {} 轮{outcome}{target}", row["round_order"]));
            } else {
                details.push(format!(
                    "{} · {} · {}{}",
                    text(&row["kind"]),
                    key,
                    event_date(&row),
                    row["position_scaled"]
                        .as_i64()
                        .map(|scaled| format!(" · 进度 {}", scaled as f64 / 10.0))
                        .unwrap_or_default()
                ));
            }
        }
    }
    let rounds = indexed(doc, "rounds", "round_id");
    for row in notes
        .values()
        .filter(|row| !row["round_id"].is_null() && !rounds.contains_key(&text(&row["round_id"])))
    {
        details.push(format!(
            "此选择舍弃所属轮次及其感想「{}」 · {}",
            text(&row["note_text"]),
            event_date(row)
        ));
    }
    if doc["game"] != other["game"] {
        details.push(format!("游戏记录 {}", text(&doc["game"])));
    }
    if details.is_empty() {
        "沿用当前轮次与进度".into()
    } else {
        details.join("；")
    }
}

pub(super) fn work(
    key: &str,
    base: Option<&Value>,
    left: &Value,
    right: &Value,
    choices: &BTreeMap<String, Side>,
    conflicts: &mut Vec<Conflict>,
) -> Result<Value> {
    let mut decisions = Decisions {
        work: key,
        local: summary(left)?,
        remote: summary(right)?,
        choices,
        conflicts,
    };
    let placeholder = json!({"rounds": [], "events": [], "assets": []});
    let mut docs = [
        base.unwrap_or(&placeholder).clone(),
        left.clone(),
        right.clone(),
    ];
    align_round_ids(&mut docs)?;
    let [before, mut local, mut remote] = docs;
    let mut work = local["work"].clone();
    for (field, value) in work.as_object_mut().unwrap() {
        let left = &local["work"][field];
        let right = &remote["work"][field];
        if let Some(merged) = three_way(base.map(|_| &before["work"][field]), left, right) {
            *value = merged;
            continue;
        }
        if field == "created_at_ms" {
            *value = left.as_i64().min(right.as_i64()).unwrap().into();
            continue;
        }
        if local["work"]["creation_request_id"].is_null()
            && matches!(
                field.as_str(),
                "title" | "source_name" | "source_snapshot_json" | "snapshot_at_ms"
            )
            && local["work"]["snapshot_at_ms"] != remote["work"]["snapshot_at_ms"]
        {
            if local["work"]["snapshot_at_ms"].as_i64() < remote["work"]["snapshot_at_ms"].as_i64()
            {
                *value = right.clone();
            }
            continue;
        }
        let label = match field.as_str() {
            "title" => "作品标题",
            "manual_details_json" => "手录资料",
            "archived_at_ms" => "归档状态",
            other => other,
        };
        if decisions.remote(&["work", field], label, text(left), text(right)) {
            *value = right.clone();
        }
    }
    let mut merged_tables = BTreeMap::new();
    for (table, id) in [("assets", "asset_key"), ("events", "event_id")] {
        let (prior, left, right) = (
            indexed(&before, table, id),
            indexed(&local, table, id),
            indexed(&remote, table, id),
        );
        let mut merged = Rows::new();
        for key in keys(&left, &right) {
            let (first, second) = (
                left.get(key).unwrap_or(&Value::Null),
                right.get(key).unwrap_or(&Value::Null),
            );
            if table == "events" && first["kind"] != "note" && second["kind"] != "note" {
                continue;
            }
            let row = joined_row(&prior, &left, &right, key).unwrap_or_else(|| {
                let display = |row: &Value| {
                    if table == "events" && !row.is_null() {
                        format!("{} · {}", event_date(row), text(&row["note_text"]))
                    } else {
                        text(row)
                    }
                };
                if decisions.remote(
                    &[table, key],
                    &format!(
                        "{} {}",
                        if table == "assets" {
                            "资源"
                        } else {
                            "感想"
                        },
                        key
                    ),
                    display(first),
                    display(second),
                ) {
                    second.clone()
                } else {
                    first.clone()
                }
            });
            if !row.is_null() {
                merged.insert(key.clone(), row);
            }
        }
        merged_tables.insert(table, merged);
    }
    let date_fields = ["time_precision", "occurred_on", "occurred_at_ms"];
    let stamp = |row: &Value| {
        Value::Array(
            date_fields
                .iter()
                .map(|field| row[*field].clone())
                .collect(),
        )
    };
    let prior = indexed(&before, "events", "event_id");
    let round_order = indexed(&local, "rounds", "round_id");
    let right_indices: BTreeMap<_, _> = records(&remote, "events")?
        .iter()
        .enumerate()
        .map(|(index, row)| (text(&row["event_id"]), index))
        .collect();
    for left in local["events"].as_array_mut().unwrap() {
        let id = text(&left["event_id"]);
        let Some(index) = right_indices.get(&id) else {
            continue;
        };
        let right = &mut remote["events"][*index];
        if left["kind"] == "note" || left["kind"] != right["kind"] || stamp(left) == stamp(right) {
            continue;
        }
        let previous = prior.get(&id).map(stamp);
        let time = three_way(previous.as_ref(), &stamp(left), &stamp(right)).unwrap_or_else(|| {
            let kind = match left["kind"].as_str() {
                Some("start" | "restart") => "开始时间",
                Some("finish") => "完成时间",
                _ => "活动时间",
            };
            let label = round_order.get(&text(&left["round_id"])).map_or_else(
                || kind.into(),
                |row| format!("第 {} 轮{kind}", row["round_order"]),
            );
            if decisions.remote(&["time", &id], &label, event_date(left), event_date(right)) {
                stamp(right)
            } else {
                stamp(left)
            }
        });
        for (index, field) in date_fields.iter().enumerate() {
            left[*field] = time[index].clone();
            right[*field] = time[index].clone();
        }
    }
    let order_sources = [local.clone(), remote.clone()];
    let mut before = before;
    for doc in [&mut before, &mut local, &mut remote] {
        doc["events"]
            .as_array_mut()
            .unwrap()
            .retain(|row| row["kind"] != "note");
    }
    let mut merged = match compatible_history(&before, &local, &remote) {
        Ok(merged) => merged,
        Err(reason) => {
            let first = history_choice(&local, &remote)?;
            let second = history_choice(&remote, &local)?;
            let notes = &merged_tables["events"];
            let use_remote = decisions.remote(
                &["history"],
                &format!("轮次与进度（{reason}）"),
                history_difference(&first, &second, notes),
                history_difference(&second, &first, notes),
            );
            if use_remote { second } else { first }
        }
    };
    merged["work"] = work;
    merged["assets"] = merged_tables
        .remove("assets")
        .unwrap()
        .into_values()
        .collect::<Vec<_>>()
        .into();
    let rounds = indexed(&merged, "rounds", "round_id");
    let mut events = indexed(&merged, "events", "event_id");
    events.extend(
        merged_tables
            .remove("events")
            .unwrap()
            .into_iter()
            .filter(|(_, row)| {
                row["round_id"].is_null() || rounds.contains_key(&text(&row["round_id"]))
            }),
    );
    let order = [&order_sources[0], &order_sources[1]];
    order_history(&mut merged, &events, &order)?;
    let canonical = records(&merged, "rounds")?
        .iter()
        .map(|row| Ok((integer(row, "round_id")?, integer(row, "round_order")?)))
        .collect::<Result<_>>()?;
    remap(&mut merged, 1, &canonical)?;
    sort_game_rounds(&mut merged);
    Ok(merged)
}
