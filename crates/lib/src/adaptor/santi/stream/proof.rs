use serde_json::Value;

pub(super) struct Pause<'a> {
    pub seq: i64,
    pub next: &'a str,
}

pub(super) struct Snapshot(pub Value);

impl Snapshot {
    fn list(&self, key: &str) -> &[Value] {
        self.0
            .get(key)
            .and_then(Value::as_array)
            .map_or(&[], Vec::as_slice)
    }

    pub(super) fn turn(&self, id: &str) -> Option<&Value> {
        self.list("turns")
            .iter()
            .find(|turn| identity(turn) == Some(id))
    }

    pub(super) fn finished(&self, turn: &Value) -> bool {
        let Some(span) = turn.pointer("/finish/span").and_then(Value::as_str) else {
            return false;
        };
        if span.trim().is_empty() {
            return false;
        }
        let mut entries = self
            .list("thinking")
            .iter()
            .filter(|entry| identity(entry) == Some(span));
        let Some(entry) = entries.next() else {
            return false;
        };
        entries.next().is_none()
            && entry["turn"] == turn["id"]
            && entry["round"]["calls"]
                .as_array()
                .is_some_and(Vec::is_empty)
    }

    pub(super) fn inputs(&self, id: &str) -> usize {
        self.drains()
            .filter(|item| item["committing_turn_id"] == id)
            .count()
    }

    fn drains(&self) -> impl Iterator<Item = &Value> {
        self.list("events")
            .iter()
            .filter(|event| event["action"] == "insert")
            .map(|event| &event["payload"])
            .filter(|item| item["kind"] == "inbox_drain")
    }

    pub(super) fn pause(&self, turn: &Value) -> Option<Pause<'_>> {
        let tail = identity(turn)?;
        let end = turn["to"].as_i64()?;
        if end < turn["from"].as_i64()? {
            return None;
        }
        let mut candidates = self
            .drains()
            .filter_map(|item| self.consumer(item, tail, end));
        let pause = candidates.next()?;
        candidates.next().is_none().then_some(pause)
    }

    fn consumer<'a>(&self, item: &'a Value, tail: &str, end: i64) -> Option<Pause<'a>> {
        let seq = item["seq"].as_i64()?;
        if seq <= end {
            return None;
        }
        let source = &item["source"];
        let kind = match source["type"].as_str()? {
            "round_handoff" if source["ref"].is_null() || source["ref"] == tail => {
                "execution_pause"
            }
            "execution_pause" if source["ref"] == tail => "execution_pause",
            "soul_memory_pause" if source["ref"] == tail => "soul_memory_pause",
            _ => return None,
        };
        let message = item["message"].as_str()?;
        let placed = self
            .list("messages")
            .iter()
            .find(|entry| entry["message"]["id"] == message && entry["relation"]["seq"] == seq)?;
        if !matches!(
            placed["message"]["kind"].as_str(),
            Some("system" | "santi_system")
        ) {
            return None;
        }
        let text = placed["text"].as_str()?;
        if field(text, "kind:") != Some(kind) || field(text, "turn:") != Some(tail) {
            return None;
        }
        let next = item["committing_turn_id"].as_str()?;
        (!next.trim().is_empty()).then_some(Pause { seq, next })
    }
}

fn identity(turn: &Value) -> Option<&str> {
    turn.get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.trim().is_empty())
}

fn field<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines()
        .find_map(|line| line.trim().strip_prefix(key))
        .map(str::trim)
}
