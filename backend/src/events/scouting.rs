use super::*;
pub(super) fn match_key(s: &Value) -> String {
    static PREFIX: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"^(?:qualification|qual|qm|q)\s*0*(\d+)($|[^a-z0-9])").unwrap()
    });
    let text = strval(s)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    PREFIX.replace(&text, "q${1}${2}").into_owned()
}
pub(super) fn measures(defs: &Value, values: &Value) -> Vec<Value> {
    arr(defs)
        .iter()
        .filter_map(|def| {
            values.get(strval(&def["id"])).map(|v| {
                let mut x = def.clone();
                x["value"] = v.clone();
                x
            })
        })
        .collect()
}
pub(super) fn validate(row: &Value, defs: &Value) -> Result<()> {
    let observed = row["status"] == "observed";
    if !observed && !row["cycles"].is_null() {
        return Err(Bad("Only observed teams can have cycles."));
    }
    if let Some(metrics) = row["metrics"].as_object() {
        for (id, n) in metrics {
            let def = arr(defs)
                .iter()
                .find(|r| r["id"] == *id)
                .ok_or(Bad("Unknown measurement."))?;
            if !observed
                || def["kind"] == "count" && n.as_f64().is_none_or(|v| v < 0. || v.fract() != 0.)
            {
                return Err(Bad("Measurement does not match published form."));
            }
        }
    }
    Ok(())
}
pub(super) fn scope<'a>(d: &'a Collections, id: &str) -> Result<&'a Value> {
    let m = find(d, "milestones", &json!(id))?;
    let mut projects = competition_projects(d, m);
    let p = projects
        .next()
        .ok_or(Conflict("Choose a robot competition."))?;
    if projects
        .chain(d["scoutingForms"].iter().filter(|f| f["eventId"] == id))
        .any(|v| v["teamId"] != p["teamId"] || v["seasonId"] != p["seasonId"])
    {
        return Err(Conflict("Competition team or season changed."));
    }
    Ok(p)
}
pub(super) fn context(d: &Collections, a: &Identity, id: &str) -> Result<Crew> {
    let c = Crew::event(d, a, id)?;
    if d["scoutingForms"].iter().any(|f| f["eventId"] == id) {
        scope(d, id)?;
    }
    Ok(c)
}
pub(super) fn run(
    d: &mut Collections,
    a: &Identity,
    id: &str,
    key: &str,
    v: Option<Value>,
) -> Result<Value> {
    let c = context(d, a, id)?;
    if v.is_some() {
        c.authorize(matches!(key, "forms" | "coverage"))?;
    }
    match (key, v) {
        ("prepare", Some(cmd)) => prepare(d, &c, id, &cmd),
        ("import", Some(cmd)) => import(d, &c, id, &cmd),
        ("forms", Some(cmd)) => publish(d, &c, id, &cmd),
        ("forms", None) => desk(d, &c, id),
        ("coverage", command) => {
            if let Some(cmd) = command {
                change(d, &c, id, &cmd)?
            }
            let mut out = coverage(d, id);
            merge(
                &mut out,
                json!({"crew":c.members,"actor":c.actor,"canManage":c.manager}),
            )?;
            Ok(out)
        }
        ("sheet", None) => reviews::sheet(d, &c, id),
        _ => Err(Missing),
    }
}

fn publish(d: &mut Collections, c: &Crew, id: &str, cmd: &Value) -> Result<Value> {
    let p = scope(d, id)?;
    let forms = &d["scoutingForms"];
    if let Ok(old) = find(d, "scoutingForms", &cmd["operationId"]) {
        if old["eventId"] == id
            && old["actorId"] == c.actor["id"]
            && ["title", "previousId", "metrics"]
                .iter()
                .all(|k| old[*k] == cmd[*k])
        {
            return Ok(item(json!(true)));
        }
        return Err(Conflict("Publication already used."));
    }
    if forms
        .iter()
        .rev()
        .find(|r| r["eventId"] == id)
        .map(|r| &r["id"])
        .unwrap_or(&Value::Null)
        != &cmd["previousId"]
    {
        return Err(Conflict("Form changed."));
    }
    let mut labels = HashSet::new();
    let mut ids = HashSet::new();
    for metric in arr(&cmd["metrics"]) {
        if !labels.insert(strval(&metric["label"]).to_lowercase())
            || !ids.insert(strval(&metric["id"]))
        {
            return Err(Conflict("Repeated metric."));
        }
        if forms.iter().any(|f| {
            arr(&f["metrics"])
                .iter()
                .any(|m| m["id"] == metric["id"] && (m != metric || f["teamId"] != p["teamId"]))
        }) {
            return Err(Conflict("Published measurements cannot change."));
        }
    }
    let form = json!({"id":cmd["operationId"],"title":cmd["title"],"metrics":cmd["metrics"],"eventId":id,"teamId":p["teamId"],"seasonId":p["seasonId"],"previousId":cmd["previousId"],"actorId":c.actor["id"],"actorName":c.actor["name"],"at":now()});
    rows(d, "scoutingForms").push(form);
    Ok(item(json!(true)))
}
fn desk(d: &Collections, c: &Crew, id: &str) -> Result<Value> {
    let p = scope(d, id)?;
    let forms = d["scoutingForms"]
        .iter()
        .filter(|f| f["teamId"] == p["teamId"]);
    let library: Vec<_> = forms
        .clone()
        .map(|f| {
            json!({"id":f["id"],"title":f["title"],"metrics":f["metrics"],
 "event":find(d,"milestones",&f["eventId"]).map(|m|&m["title"]).unwrap_or(&f["eventId"]),
 "season":find(d,"seasons",&f["seasonId"]).map(|s|&s["name"]).unwrap_or(&f["seasonId"])})
        })
        .collect();
    let versions: Vec<_> = forms.filter(|f| f["eventId"] == id).collect();
    let mut readings = vec![];
    for sheet in d["scoutingSheets"]
        .iter()
        .filter(|s| s["eventId"] == id && !s["form"].is_null())
    {
        for row in arr(&sheet["entries"]) {
            let data = &row["data"];
            if let Some(values) = data["metrics"].as_object() {
                for (metric, value) in values {
                    readings.push(json!({"version":sheet["form"]["id"],"metric":metric,"value":value,"team":data["team"],"match":data["match"],"matchKey":match_key(&data["match"]),"scout":sheet["scoutName"]}));
                }
            }
        }
    }
    Ok(json!({"versions":versions,"library":library,"readings":readings,"canManage":c.manager}))
}

fn prepare(d: &mut Collections, c: &Crew, id: &str, cmd: &Value) -> Result<Value> {
    let key = json!(hash(text(cmd, "token")?.as_bytes()));
    let sheet = if let Ok(s) = find(d, "scoutingSheets", &key) {
        if s["eventId"] != id || s["scoutId"] != c.actor["id"] {
            return Err(Conflict("This sheet belongs to another scout or event."));
        }
        s.clone()
    } else {
        let mut s = json!({"id":key,"eventId":id,"scoutId":c.actor["id"],"scoutName":c.actor["name"],"openedAt":now(),"entries":[]});
        if let Some(f) = d["scoutingForms"].iter().rev().find(|r| r["eventId"] == id) {
            s["form"] = json!({"id":f["id"],"title":f["title"],"metrics":f["metrics"]})
        }
        rows(d, "scoutingSheets").push(s.clone());
        s
    };
    let assignments: Vec<_> = arr(&coverage(d, id)["slots"])
        .iter()
        .filter(|s| s["scoutId"] == c.actor["id"] && s["complete"] == false)
        .map(|s| json!({"match":s["match"],"station":s["station"]}))
        .collect();
    let mut out =
        json!({"assignments":assignments,"schedule":schedule(d,id),"scoutName":c.actor["name"]});
    if !sheet["form"].is_null() {
        out["form"] = sheet["form"].clone();
    }
    Ok(out)
}

fn import(d: &mut Collections, c: &Crew, id: &str, cmd: &Value) -> Result<Value> {
    let key = json!(hash(text(cmd, "token")?.as_bytes()));
    let mut s = find(d, "scoutingSheets", &key)
        .map_err(|_| Bad("Unknown worksheet."))?
        .clone();
    if s["eventId"] != id || cmd["eventId"] != id {
        return Err(Bad("Worksheet belongs to another event."));
    }
    let identity = |r: &Value| (r["team"].as_u64(), match_key(&r["match"]));
    let mut observed: HashSet<_> = d["scoutingSheets"]
        .iter()
        .filter(|r| r["eventId"] == id && r["scoutId"] == s["scoutId"])
        .flat_map(|r| arr(&r["entries"]))
        .map(|r| identity(&r["data"]))
        .collect();
    let received = now();
    let mut saved = 0;
    for r in arr(&cmd["observations"]) {
        validate(r, &s["form"]["metrics"])?;
        if r["status"] == "observed"
            && r["cycles"].is_null()
            && strval(&r["note"]).is_empty()
            && r["metrics"].as_object().is_none_or(|o| o.is_empty())
        {
            return Err(Bad("Missing observation."));
        }
        if let Some(previous) = arr(&s["entries"])
            .iter()
            .find(|e| e["data"]["id"] == r["id"])
        {
            if previous["data"] == *r {
                continue;
            }
            return Err(Conflict("Observation ID already used."));
        }
        if !observed.insert(identity(r)) {
            return Err(Conflict(
                "Team already observed by this scout in that match.",
            ));
        }
        push(
            &mut s["entries"],
            json!({"data":r,"receivedAt":received,"uploaderId":c.actor["id"],"uploaderName":c.actor["name"]}),
        )?;
        saved += 1;
    }
    if saved > 0 {
        replace(d, "scoutingSheets", &s)?;
    }
    Ok(json!({"saved":saved}))
}

pub(super) fn schedule<'a>(d: &'a Collections, id: &str) -> &'a Value {
    find(d, "matchTurnarounds", &json!(id))
        .map(|r| &r["schedule"])
        .unwrap_or(&Value::Null)
}

fn coverage(d: &Collections, id: &str) -> Value {
    let matches: HashMap<_, _> = arr(&schedule(d, id)["matches"])
        .iter()
        .filter_map(|row| Some((row["match"].as_u64()?, &row["teams"])))
        .collect();
    let stations = ["Red 1", "Red 2", "Red 3", "Blue 1", "Blue 2", "Blue 3"];
    let changes: Vec<_> = d["scoutCoverage"]
        .iter()
        .filter(|r| r["eventId"] == id)
        .collect();
    let mut slots = vec![];
    let mut indexes = HashMap::new();
    let mut assigned = HashSet::new();
    for r in &changes {
        let cmd = &r["command"];
        let station = strval(&cmd["station"]);
        for n in arr(&r["matches"]) {
            let number = n.as_u64().unwrap_or_default();
            let pos = *indexes.entry((station, number)).or_insert_with(|| {
                slots.push(Value::Null);
                slots.len() - 1
            });
            let expected = stations
                .iter()
                .position(|s| *s == station)
                .and_then(|index| matches.get(&number)?.get(index));
            slots[pos] = json!({"expectedTeam":expected,"station":station,"match":n,"scoutId":cmd["toScout"],"scoutName":r["toName"],"reports":[],"complete":false});
            if let Some(actor) = cmd["toScout"].as_str() {
                assigned.insert((station, number, actor));
            }
        }
    }
    for sheet in d["scoutingSheets"].iter().filter(|s| s["eventId"] == id) {
        for r in arr(&sheet["entries"]) {
            let v = &r["data"];
            let station = strval(&v["station"]);
            let Some(m) = match_key(&v["match"])
                .strip_prefix('q')
                .and_then(|s| s.parse::<u64>().ok())
            else {
                continue;
            };
            if assigned.contains(&(station, m, strval(&sheet["scoutId"])))
                && let Some(index) = indexes.get(&(station, m))
            {
                let slot = &mut slots[*index];
                if v["status"] != "missed"
                    && (slot["expectedTeam"].is_null() || slot["expectedTeam"] == v["team"])
                {
                    slot["complete"] = json!(true)
                }
                slot["reports"].as_array_mut().unwrap().push(json!({"scoutId":sheet["scoutId"],"scoutName":sheet["scoutName"],"team":v["team"],"status":v["status"]}));
            }
        }
    }
    json!({"previousId":changes.last().map(|r|&r["id"]),"slots":slots,"changes":changes})
}
fn change(d: &mut Collections, c: &Crew, id: &str, cmd: &Value) -> Result<()> {
    if let Ok(r) = find(d, "scoutCoverage", &cmd["operationId"]) {
        if r["eventId"] == id && r["actorId"] == c.actor["id"] && r["command"] == *cmd {
            return Ok(());
        }
        return Err(Conflict("Handoff already used."));
    }
    let view = coverage(d, id);
    if cmd["previousId"] != view["previousId"] {
        return Err(Conflict("Coverage changed."));
    }
    if cmd["fromScout"] == cmd["toScout"] {
        return Err(Bad("Choose a different scout."));
    }
    let next = if cmd["toScout"].is_null() {
        Value::Null
    } else {
        c.member(&cmd["toScout"])?["name"].clone()
    };
    let slots = arr(&view["slots"]);
    let mut matches = vec![];
    for n in cmd["first"].as_u64().ok_or(Bad("Missing first match."))?
        ..=cmd["last"].as_u64().ok_or(Bad("Missing last match."))?
    {
        let slot = slots
            .iter()
            .find(|s| s["match"] == n && s["station"] == cmd["station"])
            .unwrap_or(&Value::Null);
        if slot["complete"] == true {
            continue;
        }
        if slot["scoutId"] != cmd["fromScout"]
            || !next.is_null()
                && slots.iter().any(|s| {
                    s["match"] == n
                        && s["station"] != cmd["station"]
                        && s["scoutId"] == cmd["toScout"]
                })
        {
            return Err(Conflict("Assignment conflicts with existing coverage."));
        }
        matches.push(n);
    }
    if matches.is_empty() {
        return Err(Conflict("No incomplete matches."));
    }
    rows(d,"scoutCoverage").push(json!({"id":cmd["operationId"],"eventId":id,"actorId":c.actor["id"],"actorName":c.actor["name"],"recordedAt":now(),"command":cmd,"matches":matches,"toName":next}));
    Ok(())
}
