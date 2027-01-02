use super::*;
use commands::binding_name;
use jarvis_home_common::parser::{stems, subset_stems};

fn clip_str(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let truncated: String = s.chars().take(max_chars).collect();
    format!("{truncated}…")
}

/// Как человек называет такую сущность, если в её имени этого нет: «влажность в зале» для датчика «Probe».
fn kind_words(e: &Entity) -> &'static str {
    match (e.domain(), e.attributes["device_class"].as_str().unwrap_or("")) {
        ("sensor", "temperature") => "датчик температура градусы",
        ("sensor", "humidity") => "датчик влажность",
        ("sensor", "illuminance") => "датчик освещённость яркость",
        ("sensor", "carbon_dioxide") => "датчик углекислый газ co2",
        ("sensor", "pressure" | "atmospheric_pressure") => "датчик давление",
        ("sensor", "power") => "датчик мощность",
        ("sensor", "energy") => "датчик энергия расход",
        ("sensor", "voltage") => "датчик напряжение",
        ("sensor", "battery") => "датчик батарея заряд",
        ("binary_sensor", "door" | "opening" | "garage_door") => "датчик дверь",
        ("binary_sensor", "window") => "датчик окно",
        ("binary_sensor", "motion" | "occupancy" | "presence") => "датчик движение присутствие",
        ("binary_sensor", "moisture") => "датчик протечка",
        ("binary_sensor", "smoke") => "датчик дым",
        ("sensor" | "binary_sensor", _) => "датчик",
        ("light", _) => "свет лампа",
        ("switch", "outlet") => "розетка",
        ("switch", _) => "выключатель",
        ("climate", _) => "климат кондиционер термостат",
        ("cover", _) => "штора шторы жалюзи",
        ("fan", _) => "вентилятор",
        ("vacuum", _) => "пылесос",
        ("lock", _) => "замок",
        ("camera", _) => "камера",
        ("humidifier", _) => "увлажнитель",
        _ => "",
    }
}

fn encode_iso_for_query(ts: &str) -> String {
    ts.replace(':', "%3A").replace('+', "%2B")
}

pub(crate) fn is_blocked_service(domain: &str, svc: &str) -> bool {
    matches!(
        domain,
        "hassio" | "backup" | "shell_command" | "python_script" | "pyscript" | "rest_command"
    ) || matches!(
        (domain, svc),
        ("homeassistant", "stop" | "restart" | "check_config")
            | ("recorder", "purge" | "purge_entities")
    )
}

fn filter_attributes(attrs: &Value) -> Value {
    let Some(obj) = attrs.as_object() else {
        return attrs.clone();
    };
    let mut out = serde_json::Map::new();
    for (k, v) in obj {
        if matches!(
            k.as_str(),
            "entity_picture" | "icon" | "access_token" | "supported_features" | "assumed_state" | "_ha_name"
        ) || k.starts_with("_jarvis_") {
            continue;
        }
        if let Some(s) = v.as_str()
            && s.len() > 400
        {
            out.insert(k.clone(), json!(clip_str(s, 120)));
            continue;
        }
        if let Some(arr) = v.as_array()
            && arr.len() > 24
        {
            out.insert(k.clone(), json!(format!("[{} элементов]", arr.len())));
            continue;
        }
        out.insert(k.clone(), v.clone());
    }
    Value::Object(out)
}

fn strings(raw: &Value) -> Vec<String> {
    match raw {
        Value::String(s) => s.split(',').map(|v| v.trim().to_owned()).filter(|v| !v.is_empty()).collect(),
        Value::Array(list) => list.iter().filter_map(Value::as_str).map(|v| v.trim().to_owned()).collect(),
        _ => Vec::new(),
    }
}

fn normalize_vacuum_start(args: &mut Value) -> Result<(), String> {
    let action = args["action"].as_str().unwrap_or("").trim();
    let raw = action == "call_service" && args["service"].as_str().is_some_and(|s| s.trim() == "vacuum.start");
    let id = args["entity_id"].as_str().or_else(|| args["data"]["entity_id"].as_str()).unwrap_or("").trim();
    if !raw && !(matches!(action, "start" | "turn_on") && (id.starts_with("vacuum.") || args["domain"] == "vacuum")) {
        return Ok(());
    }
    let room = ["room", "area"].iter()
        .flat_map(|key| [&args[*key], &args["data"][*key]])
        .find_map(|v| v.as_str().map(str::trim).filter(|s| !s.is_empty()));
    let rooms = args.get("rooms").or_else(|| args["data"].get("rooms"));
    if room.is_some() || rooms.is_some() || !args["data"]["area_id"].is_null() {
        if !id.is_empty() && !id.starts_with("vacuum.") || args["entity_id"].is_array() || args["data"]["entity_id"].is_array() {
            return Err("Для уборки комнаты укажи один пылесос.".into());
        }
        *args = json!({"action":"clean_room", "entity_id":id, "room":room, "rooms":rooms});
    } else if raw && id.starts_with("vacuum.") && args["data"].as_object().is_none_or(|d| d.keys().all(|k| k == "entity_id")) {
        *args = json!({"action":"start", "entity_id":id});
    }
    Ok(())
}

impl Client {
    pub(crate) async fn control(&self, args: Value) -> String {
        if let Some(id) = args["entity_id"].as_str().map(str::trim)
            && valid_entity(id)
            && self.is_entity_excluded(id)
        {
            return format!("Сущность {id} исключена из доступа.");
        }
        match self.try_control(args).await {
            Ok(s) => s,
            Err(e) => e,
        }
    }

    pub(super) async fn try_control(&self, mut args: Value) -> Result<String, String> {
        // A room is a cleaning target, never a hint to start the whole apartment.
        normalize_vacuum_start(&mut args)?;
        let a = args.as_object().ok_or("Не понял команду Home Assistant.")?;
        let get = |key: &str| a.get(key).and_then(Value::as_str).unwrap_or("").trim();
        let action = get("action");

        match action {
            "create_scene" => return self.create_scene(&args).await,
            "create_script" => return self.create_script(&args).await,
            "create_automation" => return self.create_automation(&args).await,
            "search" => return self.action_search(a).await,
            "get_state" => return self.action_get_state(get("entity_id")).await,
            "history" => return self.action_history(a).await,
            "render_template" => return self.action_render_template(get("template")).await,
            "call_service" => return self.action_call_service(a).await,
            "batch" => return Box::pin(self.action_batch(a)).await,
            "clean_room" => return Ok(Box::pin(self.run_actions(&[args])).await.join("\n")),
            _ => {}
        }

        let entity = get("entity_id").to_string();
        let area_arg = get("area");

        // Area-level turn_on / turn_off / toggle without specific entity_id
        if entity.is_empty()
            && !area_arg.is_empty()
            && matches!(action, "turn_on" | "turn_off" | "toggle")
        {
            let area_id = self
                .resolve_area_id(area_arg)
                .ok_or_else(|| format!("Комната «{area_arg}» не найдена в Home Assistant."))?;
            let svc_domain = match get("domain") {
                "" => "light",
                d if valid_entity(&format!("{d}.x")) => d,
                _ => return Err("Неверный domain.".into()),
            };
            if svc_domain == "light" {
                if let Some(done) = self.area_lights(&area_id, area_arg, action).await? {
                    return Ok(done);
                }
            }
            let area = json!(area_id);
            let data = match self.visible_targets(svc_domain, "area_id", &area).await? {
                Some(ids) => json!({"entity_id": ids}),
                None => json!({"area_id": area}),
            };
            self.service(svc_domain, action, data)
                .await
                .map_err(|e| format!("Команда не выполнена: {e}"))?;
            self.cache.lock().unwrap().fetched = None;
            return Ok(format!(
                "Команда для комнаты «{area_arg}» ({svc_domain}.{action}) передана в Home Assistant."
            ));
        }

        let ws_ready = self.ws.state.read().unwrap().connected;
        let entities = self.catalog(action != "status" && !ws_ready).await?;
        let find = |id: &str| entities.iter().find(|e| e.entity_id == id);

        if action == "status" {
            let e = find(&entity).ok_or("Устройство Home Assistant не найдено.")?;
            return Ok(format!("{}: {}.", e.name(), e.state_description()));
        }

        if !valid_entity(&entity) {
            return Err("Неверный entity_id".into());
        }
        let e = find(&entity)
            .ok_or("Устройство или сценарий Home Assistant не найден. Обнови подключение.")?;
        // «Недоступно» в HA часто мигает на секунду (потерянный пакет опроса), а само
        // устройство в сети. Команду всё равно отправляем, недоступность называем, только если она не прошла.
        let unavailable = (e.state == "unavailable").then(|| e.name().to_string());
        let domain = entity.split('.').next().unwrap_or("").to_string();

        if action == "set_climate" {
            if domain != "climate" {
                return Err("Действие set_climate поддерживается только для climate.".into());
            }
            return self.action_set_climate(&entity, e.name(), a).await;
        }

        if action == "media_control" {
            if domain != "media_player" {
                return Err("Управление медиа поддерживается только для media_player.".into());
            }
            return self.action_media_control(&entity, e.name(), a).await;
        }

        let mut data = json!({"entity_id": entity});
        let (svc_domain, service): (&str, &str) = match (action, domain.as_str()) {
            (
                "turn_on" | "turn_off",
                "light"
                | "switch"
                | "fan"
                | "climate"
                | "input_boolean"
                | "media_player"
                | "automation"
                | "humidifier"
                | "water_heater",
            ) => (&domain, action),
            (
                "toggle",
                "light" | "switch" | "fan" | "climate" | "cover" | "input_boolean" | "automation",
            ) => (&domain, "toggle"),
            ("open_cover" | "close_cover" | "stop_cover", "cover") => (&domain, action),
            ("set_cover_position", "cover") => {
                let pos = a
                    .get("position")
                    .and_then(Value::as_u64)
                    .ok_or("Укажи позицию штор (0–100).")?;
                data["position"] = json!(pos.min(100));
                ("cover", "set_cover_position")
            }
            ("set_temperature", "climate" | "water_heater") => {
                let temp = a
                    .get("temperature")
                    .and_then(Value::as_f64)
                    .ok_or("Укажи температуру.")?;
                data["temperature"] = json!(temp);
                (&domain, "set_temperature")
            }
            ("lock" | "unlock", "lock") => ("lock", action),
            ("press", "button" | "input_button") => (&domain, "press"),
            ("select_option", "select" | "input_select") => {
                let opt = get("option");
                if opt.is_empty() {
                    return Err("Укажи option.".into());
                }
                data["option"] = json!(opt);
                (&domain, "select_option")
            }
            ("set_value", "number" | "input_number") => {
                let v = a
                    .get("value")
                    .and_then(|v| {
                        v.as_f64()
                            .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
                    })
                    .ok_or("Укажи числовое значение value.")?;
                data["value"] = json!(v);
                (&domain, "set_value")
            }
            ("set_value", "text" | "input_text") => {
                let v = a
                    .get("value")
                    .and_then(Value::as_str)
                    .ok_or("Укажи текстовое значение value.")?;
                data["value"] = json!(v);
                (&domain, "set_value")
            }
            ("turn_on", "script") => {
                if let Some(vars) = a.get("data").filter(|v| v.is_object()) {
                    data["variables"] = vars.clone();
                }
                ("script", "turn_on")
            }
            ("turn_on", "scene") => ("scene", "turn_on"),
            ("trigger", "automation") => ("automation", "trigger"),
            ("turn_off", "vacuum") => ("vacuum", "stop"),
            ("turn_on", "vacuum") => ("vacuum", "start"),
            ("start" | "pause" | "stop" | "return_to_base" | "locate", "vacuum") => {
                ("vacuum", action)
            }
            ("start", "timer") => {
                let dur = get("duration");
                if !dur.is_empty() {
                    data["duration"] = json!(dur);
                }
                ("timer", "start")
            }
            ("pause", "timer") => ("timer", "pause"),
            ("stop", "timer") => ("timer", "cancel"),
            _ => return Err("Такое действие для этого устройства не поддерживается.".into()),
        };

        if domain == "light" && service == "turn_on" {
            if let Some(b) = a.get("brightness_pct").and_then(Value::as_u64) {
                data["brightness_pct"] = json!(b.min(100));
            }
            if let Some(rgb) = a
                .get("rgb_color")
                .filter(|v| v.as_array().is_some_and(|arr| arr.len() == 3))
            {
                data["rgb_color"] = rgb.clone();
            } else if let Some((r, g, b)) = a
                .get("color")
                .and_then(Value::as_str)
                .and_then(jarvis_home_common::parser::hex_to_rgb)
            {
                data["rgb_color"] = json!([r, g, b]);
            }
            if let Some(k) = a.get("color_temp_kelvin").and_then(Value::as_u64) {
                data["color_temp_kelvin"] = json!(k);
            }
            if let Some(eff) = a.get("effect").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                data["effect"] = json!(eff);
            }
        } else if domain == "fan" && service == "turn_on" {
            if let Some(p) = a.get("percentage").and_then(Value::as_u64) {
                data["percentage"] = json!(p.min(100));
            }
            if let Some(preset) = a
                .get("preset_mode")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                data["preset_mode"] = json!(preset);
            }
        }

        let vacuum_start = domain == "vacuum" && service == "start";
        if vacuum_start && e.state == "cleaning" {
            return Ok("Пылесос уже убирает. Повторно уборку не запускал.".into());
        }
        self.service(svc_domain, service, data).await.map_err(|e| match &unavailable {
            Some(name) => format!("Устройство «{name}» сейчас недоступно: {e}"),
            None => format!("Команда не выполнена: {e}"),
        })?;
        self.cache.lock().unwrap().fetched = None;

        if domain == "vacuum" && service == "stop" {
            let _ = tokio::time::timeout(Duration::from_secs(2), self.stop_base(&entity, &entities)).await;
        }
        if [
            "vacuum",
            "light",
            "switch",
            "cover",
            "lock",
            "fan",
            "humidifier",
            "water_heater",
        ]
        .contains(&domain.as_str())
            && !matches!(action, "locate" | "set_cover_position")
        {
            let prev_state = e.state.clone();
            let wait = async {
                loop {
                    if let Ok(current) = self.state(&entity).await {
                        let matched = match service {
                            "start" => current.state == "cleaning",
                            "pause" => current.state == "paused",
                            "stop" => {
                                ["idle", "docked", "paused"].contains(&current.state.as_str())
                            }
                            "return_to_base" => {
                                ["returning", "docked"].contains(&current.state.as_str())
                            }
                            "turn_on" => {
                                current.state == "on"
                                    || (domain == "water_heater" && current.state != "off")
                            }
                            "turn_off" => current.state == "off",
                            "toggle" => current.state != prev_state,
                            "lock" => ["locked", "locking"].contains(&current.state.as_str()),
                            "unlock" => {
                                ["unlocked", "unlocking"].contains(&current.state.as_str())
                            }
                            "open_cover" => ["open", "opening"].contains(&current.state.as_str()),
                            "close_cover" => {
                                ["closed", "closing"].contains(&current.state.as_str())
                            }
                            "stop_cover" => true,
                            _ => false,
                        };
                        if matched {
                            return format!(
                                "{}: {}.",
                                current.name(),
                                current.state_description()
                            );
                        }
                        if action == "return_to_base" && current.state == "idle" {
                            let prefix = format!(
                                "sensor.{}_charging_state_",
                                entity.trim_start_matches("vacuum.")
                            );
                            if self
                                .catalog(true)
                                .await
                                .unwrap_or_default()
                                .iter()
                                .any(|e| {
                                    e.entity_id.starts_with(&prefix)
                                        && e.state.eq_ignore_ascii_case("charging")
                                })
                            {
                                return format!("{}: на базе, заряжается.", current.name());
                            }
                        }
                    }
                    tokio::time::sleep(Duration::from_millis(400)).await;
                }
            };
            if let Ok(result) = tokio::time::timeout(Duration::from_secs(3), wait).await {
                return Ok(result);
            }
        }
        if vacuum_start {
            return Err("Не удалось подтвердить запуск уборки. Home Assistant принял команду, но пылесос не сообщил о начале уборки.".into());
        }
        Ok(format!(
            "Команда для «{}» передана в Home Assistant.",
            e.name()
        ))
    }

    async fn action_set_climate(
        &self,
        entity: &str,
        name: &str,
        a: &serde_json::Map<String, Value>,
    ) -> Result<String, String> {
        let mut called = false;
        if let Some(mode) = a.get("hvac_mode").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            self.service(
                "climate",
                "set_hvac_mode",
                json!({"entity_id": entity, "hvac_mode": mode}),
            )
            .await
            .map_err(|e| format!("Команда не выполнена: {e}"))?;
            called = true;
        }
        if let Some(temp) = a.get("temperature").and_then(Value::as_f64) {
            self.service(
                "climate",
                "set_temperature",
                json!({"entity_id": entity, "temperature": temp}),
            )
            .await
            .map_err(|e| format!("Команда не выполнена: {e}"))?;
            called = true;
        }
        if let Some(fan) = a.get("fan_mode").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            self.service(
                "climate",
                "set_fan_mode",
                json!({"entity_id": entity, "fan_mode": fan}),
            )
            .await
            .map_err(|e| format!("Команда не выполнена: {e}"))?;
            called = true;
        }
        if let Some(swing) = a.get("swing_mode").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            self.service(
                "climate",
                "set_swing_mode",
                json!({"entity_id": entity, "swing_mode": swing}),
            )
            .await
            .map_err(|e| format!("Команда не выполнена: {e}"))?;
            called = true;
        }
        if let Some(preset) = a.get("preset_mode").and_then(Value::as_str).filter(|s| !s.is_empty())
        {
            self.service(
                "climate",
                "set_preset_mode",
                json!({"entity_id": entity, "preset_mode": preset}),
            )
            .await
            .map_err(|e| format!("Команда не выполнена: {e}"))?;
            called = true;
        }
        if !called {
            return Err("Укажи параметр климата (температуру, режим, вентилятор или обдув).".into());
        }
        self.cache.lock().unwrap().fetched = None;
        if let Ok(cur) = self.state(entity).await {
            return Ok(format!("{}: {}.", cur.name(), cur.state_description()));
        }
        Ok(format!("Настройки климата для «{name}» обновлены."))
    }

    async fn action_media_control(
        &self,
        entity: &str,
        name: &str,
        a: &serde_json::Map<String, Value>,
    ) -> Result<String, String> {
        let cmd = a.get("command").and_then(Value::as_str).unwrap_or("").trim();
        let mut data = json!({"entity_id": entity});
        let svc = match cmd {
            "play" => "media_play",
            "pause" => "media_pause",
            "stop" => "media_stop",
            "next" => "media_next_track",
            "previous" | "prev" => "media_previous_track",
            "volume_set" => {
                let lvl = a
                    .get("volume_level")
                    .and_then(Value::as_f64)
                    .ok_or("Укажи громкость volume_level от 0.0 до 1.0.")?;
                data["volume_level"] = json!(lvl.clamp(0.0, 1.0));
                "volume_set"
            }
            "mute" => {
                data["is_volume_muted"] = json!(true);
                "volume_mute"
            }
            "unmute" => {
                data["is_volume_muted"] = json!(false);
                "volume_mute"
            }
            _ => return Err("Неизвестная команда media_control.".into()),
        };
        self.service("media_player", svc, data)
            .await
            .map_err(|e| format!("Команда не выполнена: {e}"))?;
        self.cache.lock().unwrap().fetched = None;
        Ok(format!("{name}: команда {cmd} выполнена."))
    }

    fn resolve_rooms(&self, a: &serde_json::Map<String, Value>) -> Result<Vec<(&Room, String)>, String> {
        let entity_filter = a.get("entity_id").and_then(Value::as_str).unwrap_or("").trim();
        let mut room_queries: Vec<String> = a
            .get("rooms")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        if room_queries.is_empty() {
            let single = a.get("room").and_then(Value::as_str).unwrap_or("").trim();
            if single.is_empty() {
                return Err("Какую комнату убрать?".into());
            }
            if single.contains(',') || single.contains(" и ") {
                let split_parts: Vec<String> = single
                    .replace(" и ", ",")
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                if split_parts.len() > 1
                    && split_parts.iter().all(|part| {
                        self.cfg
                            .rooms
                            .iter()
                            .any(|r| binding_name(r, part) && (entity_filter.is_empty() || r.vacuum == entity_filter))
                    })
                {
                    room_queries = split_parts;
                } else {
                    room_queries.push(single.to_string());
                }
            } else {
                room_queries.push(single.to_string());
            }
        }

        let mut resolved = Vec::with_capacity(room_queries.len());
        for rq in room_queries {
            let matches: Vec<&Room> = self
                .cfg
                .rooms
                .iter()
                .filter(|r| {
                    binding_name(r, &rq) && (entity_filter.is_empty() || r.vacuum == entity_filter)
                })
                .collect();
            if matches.is_empty() {
                return Err(format!(
                    "Уборка комнаты «{rq}» ещё не настроена для этого пылесоса. Всю квартиру вместо неё не запускаю."
                ));
            }
            if matches.len() != 1 {
                return Err("Для этой комнаты несколько пылесосов. Уточни устройство.".into());
            }
            resolved.push((matches[0], rq));
        }
        Ok(resolved)
    }

    async fn action_clean_room(
        &self,
        resolved: &[&Room],
        first_query: &str,
    ) -> Result<String, String> {
        let r = resolved[0];
        for id in [&r.vacuum, &r.entity] {
            if !id.is_empty() && self.is_entity_excluded(id) {
                return Err(format!("Сущность {id} исключена из доступа."));
            }
        }
        let ws_ready = self.ws.state.read().unwrap().connected;
        let entities = self.catalog(!ws_ready).await?;
        let find = |id: &str| entities.iter().find(|e| e.entity_id == id);
        let multiple = resolved.len() > 1;
        if multiple && resolved.iter().any(|other| other.entity != r.entity || other.result_entity != r.result_entity) {
            return Err("Для уборки нескольких комнат нужен один совместимый сценарий или действие пылесоса.".into());
        }

        // A service response alone does not confirm that the robot started.
        if !multiple || r.entity.starts_with("script.") {
            let room_label = if multiple {
                resolved.iter().map(|r| r.name.as_str()).collect::<Vec<_>>().join(", ")
            } else {
                first_query.to_owned()
            };
            let result_entity = r.result_entity.clone();
            let result_vacuum = r.vacuum.as_str();
            let was_cleaning = find(result_vacuum).is_some_and(|e| e.state == "cleaning");
            let mut ids = r.room_ids.clone();
            if !r.info_entity.is_empty() {
                let map = find(&r.info_entity)
                    .and_then(rooms::parse_rooms)
                    .ok_or("Не получилось прочитать актуальную карту комнат пылесоса.")?;
                let mr = map.rooms.iter().find(|v| v.name == r.info_room).ok_or(
                    "Комната на карте пылесоса изменилась. Обнови список комнат в подключении Home Assistant.",
                )?;
                ids = match &mr.id {
                    Value::String(s) => s.clone(),
                    Value::Number(n) => n.to_string(),
                    _ => return Err("Неверный номер комнаты на карте пылесоса.".into()),
                };
            }
            let target_entity = r.entity.clone();
            if !valid_entity(&target_entity) {
                return Err("Неверный entity_id".into());
            }
            let e = find(&target_entity)
                .ok_or("Устройство или сценарий Home Assistant не найден. Обнови подключение.")?;
            if e.state == "unavailable" {
                return Err(format!("Устройство «{}» сейчас недоступно.", e.name()));
            }
            let domain = target_entity.split('.').next().unwrap_or("");
            let mut data = json!({"entity_id": target_entity});
            let service = match domain {
                "script" => {
                    if multiple {
                        data["variables"] = self.room_script_variables(resolved).await.ok_or_else(|| format!(
                            "Сценарий не поддерживает совместную уборку комнат «{room_label}». Нужен общий массив segments или rooms."
                        ))?;
                    } else if let Some(vars) = r.service_data.as_object()
                        && !vars.is_empty()
                    {
                        data["variables"] = Value::Object(vars.clone());
                    }
                    "turn_on"
                }
                "notify" | "text" => {
                    if ids.is_empty() {
                        return Err("У комнаты не указаны номера зон на карте пылесоса.".into());
                    }
                    let value = format!("'{}'", ids.replace('\'', "''"));
                    if domain == "notify" {
                        data["message"] = value.into();
                        "send_message"
                    } else {
                        data["value"] = value.into();
                        "set_value"
                    }
                }
                "vacuum" => {
                    data["segments"] = json!(rooms::segments(&ids)?);
                    "vacuum_clean_segment"
                }
                _ => {
                    return Err(
                        "Для комнаты нужен сценарий уборки или действие пылесоса из Home Assistant."
                            .into(),
                    );
                }
            };
            let target = if multiple { format!("комнат «{room_label}»") } else { format!("комнаты «{room_label}»") };
            let requested = jiff::Timestamp::now();
            self.service(if domain == "vacuum" { "dreame_vacuum" } else { domain }, service, data)
                .await
                .map_err(|e| format!("Команда не выполнена: {e}"))?;
            self.cache.lock().unwrap().fetched = None;
            if !result_entity.is_empty() || (!result_vacuum.is_empty() && !was_cleaning) {
                let wait = async {
                    loop {
                        if !result_entity.is_empty()
                            && let Ok(result) = self.state(&result_entity).await
                            && result.newer_than(requested)
                        {
                            let ack: Value =
                                serde_json::from_str(&result.state).unwrap_or_default();
                            if let Some(code) = ack["code"].as_i64() {
                                return if code == 0 {
                                    Ok(format!(
                                        "Пылесос подтвердил команду уборки {target}."
                                    ))
                                } else {
                                    Err(format!(
                                        "Пылесос отклонил уборку {target}, код {code}."
                                    ))
                                };
                            }
                        }
                        // A script can start asynchronously and has no Xiaomi result sensor.
                        // A fresh battery update on an already moving robot proves nothing.
                        if !was_cleaning && !result_vacuum.is_empty()
                            && let Ok(robot) = self.state(result_vacuum).await
                            && robot.state == "cleaning" && robot.newer_than(requested)
                        {
                            if multiple {
                                return Ok(format!("Пылесос начал уборку. Запрошены комнаты «{room_label}»."));
                            }
                            return Ok(format!("Пылесос начал уборку. Выбрана комната «{room_label}»."));
                        }
                        tokio::time::sleep(Duration::from_millis(400)).await;
                    }
                };
                if let Ok(result) = tokio::time::timeout(Duration::from_secs(5), wait).await
                {
                    return result;
                }
            }
            // script.turn_on returns before the script finishes. The robot may still
            // be preparing, so a timeout is not a reason to send the command again.
            if domain == "script" {
                return Ok(format!(
                    "Home Assistant принял команду уборки {target}. Начало уборки пока не подтверждено. Проверь статус пылесоса чуть позже."
                ));
            }
            return Err(format!(
                "Не удалось подтвердить уборку {target}. Home Assistant принял команду, но подтверждения от пылесоса нет."
            ));
        }

        // Multiple rooms
        let dreame = r.entity.starts_with("vacuum.");
        if matches!(r.entity.split('.').next(), Some("notify" | "text" | "vacuum")) {
            let mut combined_ids = Vec::new();
            for r in resolved {
                let mut id = r.room_ids.clone();
                if !r.info_entity.is_empty()
                    && let Some(map) = find(&r.info_entity).and_then(rooms::parse_rooms)
                    && let Some(mr) = map.rooms.iter().find(|v| v.name == r.info_room)
                {
                    id = match &mr.id {
                        Value::String(s) => s.clone(),
                        Value::Number(n) => n.to_string(),
                        _ => return Err("Неверный номер комнаты на карте пылесоса.".into()),
                    };
                } else if dreame || !r.info_entity.is_empty() {
                    return Err("Комната на карте пылесоса изменилась. Обнови список комнат в подключении Home Assistant.".into());
                }
                if id.is_empty() {
                    return Err("У одной из комнат не указан номер зоны на карте пылесоса.".into());
                }
                for segment in id.split(',').map(str::trim) {
                    if !combined_ids.iter().any(|s| s == segment) {
                        combined_ids.push(segment.to_owned());
                    }
                }
            }
            let target_entity = &resolved[0].entity;
            let domain = target_entity.split('.').next().unwrap_or("");
            let value = format!("'{}'", combined_ids.join(",").replace('\'', "''"));
            let mut data = json!({"entity_id": target_entity});
            let svc = if dreame {
                data["segments"] = json!(rooms::segments(&combined_ids.join(","))?);
                "vacuum_clean_segment"
            } else if domain == "notify" {
                data["message"] = value.into();
                "send_message"
            } else {
                data["value"] = value.into();
                "set_value"
            };
            self.service(if dreame { "dreame_vacuum" } else { domain }, svc, data)
                .await
                .map_err(|e| format!("Команда не выполнена: {e}"))?;
            self.cache.lock().unwrap().fetched = None;
            let names: Vec<&str> = resolved.iter().map(|r| r.name.as_str()).collect();
            return Ok(format!(
                "Команда для комнат «{}» передана в Home Assistant. Начало уборки не подтверждено.",
                names.join(", ")
            ));
        }

        Err("Несовместимые типы действий уборки для выбранных комнат.".into())
    }

    async fn room_script_variables(&self, rooms: &[&Room]) -> Option<Value> {
        let first = rooms[0];
        let mut vars = first.service_data.as_object()?.clone();
        let mut keys = ["segments", "rooms", "room_id", "room"].into_iter().filter(|k| vars.contains_key(*k));
        let key = keys.next()?;
        if keys.next().is_some() {
            return None;
        }
        vars.remove(key);
        let output = match key {
            "room_id" => "segments",
            "room" => "rooms",
            _ => key,
        };
        // Only promote a scalar if the script advertises the corresponding list field.
        if output != key {
            let base = validate_url(&self.cfg.url).ok()?;
            let fields = tokio::time::timeout(
                Duration::from_millis(800),
                ws::fetch_script_fields(&base, &self.cfg.token, &self.http),
            ).await.ok()??;
            if !fields.get(&first.entity)?.iter().any(|k| k == output) {
                return None;
            }
        }
        let mut values = Vec::new();
        for room in rooms {
            let mut data = room.service_data.as_object()?.clone();
            let value = data.remove(key)?;
            if data != vars {
                return None;
            }
            let items = if key == output {
                value.as_array().filter(|a| !a.is_empty())?.as_slice()
            } else {
                std::slice::from_ref(&value)
            };
            for item in items {
                if !(item.is_u64() || output == "rooms" && item.as_str().is_some_and(|s| !s.trim().is_empty())) {
                    return None;
                }
                if !values.contains(item) {
                    values.push(item.clone());
                }
            }
        }
        vars.insert(output.into(), Value::Array(values));
        Some(Value::Object(vars))
    }

    /// «Свет в комнате» по нашему пониманию света: настенные клавиши без комнаты в HA,
    /// ручные комнаты и типы со страницы «Умный дом», без дисплеев и подсветок приборов.
    /// None — в комнате нет света, пусть решает сам HA по area_id.
    async fn area_lights(&self, area_id: &str, area_name: &str, action: &str) -> Result<Option<String>, String> {
        let entities = self.catalog(false).await?;
        let targets: Vec<&Entity> = {
            let st = self.ws.state.read().unwrap();
            entities
                .iter()
                .filter(|e| {
                    !self.is_excluded(e)
                        && fast::is_lighting(e)
                        && self.area_of(&st, &e.entity_id).is_some_and(|a| a.area_id == area_id)
                })
                .collect()
        };
        let targets = fast::prefer_main_light(targets, action != "turn_off");
        if targets.is_empty() {
            return Ok(None);
        }
        let mut by_domain: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for e in &targets {
            by_domain.entry(e.domain()).or_default().push(e.entity_id.as_str());
        }
        for (domain, ids) in by_domain {
            self.service(domain, action, json!({"entity_id": ids}))
                .await
                .map_err(|e| format!("Команда не выполнена: {e}"))?;
        }
        self.cache.lock().unwrap().fetched = None;
        let names: Vec<&str> = targets.iter().map(|e| e.name()).collect();
        Ok(Some(format!("Свет в комнате «{area_name}»: {} ({action}).", names.join(", "))))
    }

    async fn action_search(
        &self,
        a: &serde_json::Map<String, Value>,
    ) -> Result<String, String> {
        let query = a.get("query").and_then(Value::as_str).unwrap_or("").trim();
        let domain_filter = a.get("domain").and_then(Value::as_str).unwrap_or("").trim();
        let area_filter = a.get("area").and_then(Value::as_str).unwrap_or("").trim();
        let target_area_id = if !area_filter.is_empty() {
            self.resolve_area_id(area_filter)
        } else {
            None
        };
        let entities = self.catalog(false).await?;
        let q_norm = norm(query);
        let q_stems = stems(query);
        let st = self.ws.state.read().unwrap();

        let mut hits: Vec<String> = Vec::new();
        // Слова запроса разошлись по имени, комнате и виду датчика: «зал температура» (#5).
        let mut spread: Vec<String> = Vec::new();
        for e in &entities {
            if self.is_excluded(e) {
                continue;
            }
            let mut exact = true;
            if !domain_filter.is_empty() && e.domain() != domain_filter {
                continue;
            }
            let area = self.area_of(&st, &e.entity_id);
            if !area_filter.is_empty() {
                let area_hit = area.is_some_and(|ar| {
                    target_area_id.as_deref() == Some(ar.area_id.as_str())
                        || norm(&ar.name).contains(&norm(area_filter))
                });
                if !area_hit {
                    continue;
                }
            }
            if !q_norm.is_empty() {
                let area_name = area.map(|ar| ar.name.as_str()).unwrap_or("");
                let aliases = self.merged_aliases(&st, &e.entity_id);
                let alias_hit = aliases.iter().any(|al| {
                    norm(al).contains(&q_norm)
                        || (!q_stems.is_empty() && subset_stems(&q_stems, &stems(al)))
                });
                // «Поворот вправо» сам по себе безымянный: ищем и по устройству, которому он принадлежит.
                let device = st.device_name(&e.entity_id);
                let device_hit = !device.is_empty()
                    && (norm(device).contains(&q_norm)
                        || (!q_stems.is_empty() && subset_stems(&q_stems, &stems(&format!("{device} {}", e.name())))));
                let text_hit = device_hit
                    || e.entity_id.to_lowercase().contains(&query.to_lowercase())
                    || norm(&e.entity_id).contains(&q_norm)
                    || norm(e.name()).contains(&q_norm)
                    || norm(area_name).contains(&q_norm)
                    || (!q_stems.is_empty()
                        && (subset_stems(&q_stems, &stems(e.name()))
                            || (!area_name.is_empty()
                                && subset_stems(&q_stems, &stems(area_name)))));
                if !alias_hit && !text_hit {
                    let names = self.merged_aliases(&st, &e.entity_id);
                    let rooms = area.iter().flat_map(|ar| ar.aliases.iter().map(String::as_str));
                    let words: Vec<&str> = names
                        .iter()
                        .map(String::as_str)
                        .chain(rooms)
                        .chain([area_name, device, e.name(), kind_words(e)])
                        .collect();
                    if !subset_stems(&q_stems, &stems(&words.join(" "))) {
                        continue;
                    }
                    exact = false;
                }
            }
            let area_tag = area
                .map(|ar| format!(" [{}]", ar.name))
                .unwrap_or_default();
            let device = st.device_name(&e.entity_id);
            let device_tag = if device.is_empty() || norm(e.name()).contains(&norm(device)) {
                String::new()
            } else {
                format!(" (устройство «{device}»)")
            };
            let list = if exact { &mut hits } else { &mut spread };
            if list.len() >= 25 {
                continue;
            }
            list.push(format!(
                "{} «{}»{device_tag}{area_tag}: {}",
                e.entity_id,
                e.name(),
                e.state_description()
            ));
            if hits.len() >= 25 {
                break;
            }
        }
        hits.extend(spread);
        hits.truncate(25);
        if hits.is_empty() {
            Ok("Ничего не найдено в Home Assistant.".into())
        } else {
            Ok(hits.join("\n"))
        }
    }

    async fn action_get_state(&self, entity_id: &str) -> Result<String, String> {
        if !valid_entity(entity_id) {
            return Err("Укажи корректный entity_id.".into());
        }
        let e = self.state(entity_id).await?;
        let area_tag = self
            .area_name_for(entity_id)
            .map(|a| format!(" (комната: {a})"))
            .unwrap_or_default();
        let attrs = serde_json::to_string(&filter_attributes(&e.attributes)).unwrap_or_default();
        Ok(format!(
            "{} «{}»{area_tag}: {} (обновлено: {})\nАтрибуты: {}",
            e.entity_id,
            e.name(),
            e.state_description(),
            e.last_updated,
            clip_str(&attrs, 2800)
        ))
    }

    async fn action_history(
        &self,
        a: &serde_json::Map<String, Value>,
    ) -> Result<String, String> {
        let entity_id = a.get("entity_id").and_then(Value::as_str).unwrap_or("").trim();
        if !valid_entity(entity_id) {
            return Err("Укажи корректный entity_id для history.".into());
        }
        let hours = a
            .get("hours")
            .and_then(Value::as_f64)
            .unwrap_or(24.0)
            .clamp(0.1, 168.0);
        let now_s = jiff::Timestamp::now().as_second();
        let start_s = now_s.saturating_sub((hours * 3600.0).round() as i64);
        let start_ts = jiff::Timestamp::from_second(start_s)
            .unwrap_or_else(|_| jiff::Timestamp::now())
            .to_string();
        let path = format!(
            "history/period/{}?filter_entity_id={entity_id}&minimal_response&no_attributes",
            encode_iso_for_query(&start_ts)
        );
        let val = self.request(reqwest::Method::GET, &path, None).await?;
        let points = val
            .as_array()
            .and_then(|outer| outer.first())
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if points.is_empty() {
            return Ok(format!(
                "За последние {hours:.0} ч записей истории для {entity_id} нет."
            ));
        }
        let nums: Vec<f64> = points
            .iter()
            .filter_map(|p| p["state"].as_str()?.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .collect();
        if nums.len() >= 2 && nums.len() * 2 >= points.len() {
            let min = nums.iter().copied().fold(f64::INFINITY, f64::min);
            let max = nums.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let avg = nums.iter().sum::<f64>() / nums.len() as f64;
            let first = nums.first().copied().unwrap_or(0.0);
            let last = nums.last().copied().unwrap_or(0.0);
            return Ok(format!(
                "История {entity_id} за {hours:.1} ч ({} точек): сейчас {last:.2}, начало {first:.2}, мин {min:.2}, макс {max:.2}, среднее {avg:.2}.",
                nums.len()
            ));
        }
        let mut transitions: Vec<String> = Vec::new();
        let mut prev: Option<&str> = None;
        for p in &points {
            let st = p["state"].as_str().unwrap_or("?");
            if prev != Some(st) {
                let ts = p["last_changed"]
                    .as_str()
                    .or_else(|| p["last_updated"].as_str())
                    .unwrap_or("");
                let short_ts = ts.get(..19).unwrap_or(ts).replace('T', " ");
                transitions.push(format!("{} @ {short_ts}Z", state_text(st)));
                prev = Some(st);
            }
        }
        let total = transitions.len();
        let recent: Vec<String> = transitions.into_iter().rev().take(8).collect();
        Ok(format!(
            "История {entity_id} за {hours:.1} ч (изменений: {total}, от новых к старым): {}",
            recent.join("; ")
        ))
    }

    async fn action_render_template(&self, template: &str) -> Result<String, String> {
        if template.is_empty() {
            return Err("Укажи шаблон template.".into());
        }
        if template.len() > 4096 {
            return Err("Шаблон слишком длинный (максимум 4096 байт).".into());
        }
        let out = self
            .request_text(
                reqwest::Method::POST,
                "template",
                Some(json!({"template": template})),
            )
            .await?;
        let clean = out.trim();
        if clean.is_empty() {
            Ok("Шаблон вернул пустой результат.".into())
        } else {
            Ok(clip_str(clean, 3000))
        }
    }

    fn validate_service_entity_id(&self, raw: &Value) -> Result<(), String> {
        let check_one = |id: &str| -> Result<(), String> {
            let trimmed = id.trim();
            if trimmed.is_empty()
                || trimmed.eq_ignore_ascii_case("all")
                || !valid_entity(trimmed)
            {
                return Err("Неверный entity_id.".into());
            }
            if self.is_entity_excluded(trimmed) {
                return Err(format!("Сущность {trimmed} исключена из доступа."));
            }
            Ok(())
        };
        match raw {
            Value::String(s) => {
                if s.trim().is_empty() {
                    return Err("Неверный entity_id.".into());
                }
                for part in s.split(',') {
                    check_one(part)?;
                }
                Ok(())
            }
            Value::Array(arr) => {
                if arr.is_empty() {
                    return Err("Неверный entity_id.".into());
                }
                for v in arr {
                    let Some(s) = v.as_str() else {
                        return Err("Неверный entity_id.".into());
                    };
                    check_one(s)?;
                }
                Ok(())
            }
            _ => Err("Неверный entity_id.".into()),
        }
    }

    async fn visible_targets(&self, domain: &str, key: &str, raw: &Value) -> Result<Option<Vec<String>>, String> {
        let wanted = strings(raw);
        let entities = self.catalog(false).await?;
        let targets: Vec<&Entity> = {
            let st = self.ws.state.read().unwrap();
            entities
                .iter()
                .filter(|e| domain == "homeassistant" || e.domain() == domain)
                .filter(|e| {
                    let meta = st.entity_meta.get(&e.entity_id);
                    let owner = match key {
                        "area_id" => self.area_of(&st, &e.entity_id).map(|a| a.area_id.as_str()),
                        _ => meta.and_then(|m| m.device_id.as_deref()),
                    };
                    meta.is_none_or(|m| m.entity_category.is_none())
                        && owner.is_some_and(|id| wanted.iter().any(|w| w == id))
                })
                .collect()
        };
        let (hidden, visible): (Vec<&Entity>, Vec<&Entity>) = targets.into_iter().partition(|e| self.is_excluded(e));
        if hidden.is_empty() {
            return Ok(None);
        }
        if visible.is_empty() {
            return Err("Все подходящие устройства исключены из доступа.".into());
        }
        Ok(Some(visible.into_iter().map(|e| e.entity_id.clone()).collect()))
    }

    async fn action_call_service(
        &self,
        a: &serde_json::Map<String, Value>,
    ) -> Result<String, String> {
        let svc_raw = a.get("service").and_then(Value::as_str).unwrap_or("").trim();
        let Some((domain, svc)) = svc_raw.split_once('.') else {
            return Err("Укажи сервис в формате domain.service.".into());
        };
        if !valid_entity(svc_raw) {
            return Err("Неверное имя сервиса Home Assistant.".into());
        }
        if is_blocked_service(domain, svc) {
            return Err(format!("Вызов системного сервиса {svc_raw} запрещён."));
        }
        let mut payload = a
            .get("data")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        if let Some(eid_val) = a.get("entity_id").filter(|v| !v.is_null()) {
            match eid_val.as_str() {
                Some(s) => {
                    let trimmed = s.trim();
                    if !trimmed.is_empty() {
                        payload.insert("entity_id".into(), json!(trimmed));
                    }
                }
                None => {
                    payload.insert("entity_id".into(), eid_val.clone());
                }
            }
        }
        if let Some(eid_val) = payload.get("entity_id") {
            self.validate_service_entity_id(eid_val)?;
        }
        if let Some(area) = a
            .get("area")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let Some(area_id) = self.resolve_area_id(area) else {
                return Err(format!("Не найдена комната «{area}»."));
            };
            payload.insert("area_id".into(), json!(area_id));
        }
        if domain == "script"
            && !matches!(svc, "turn_on" | "turn_off" | "toggle" | "reload")
            && self.is_entity_excluded(svc_raw)
        {
            return Err(format!("Сущность {svc_raw} исключена из доступа."));
        }
        for key in ["area_id", "device_id"] {
            let Some(raw) = payload.get(key).filter(|v| !v.is_null()).cloned() else { continue };
            let Some(mut ids) = self.visible_targets(domain, key, &raw).await? else { continue };
            payload.shift_remove(key);
            ids.extend(strings(payload.get("entity_id").unwrap_or(&Value::Null)));
            payload.insert("entity_id".into(), json!(ids));
        }
        if (payload.contains_key("floor_id") || payload.contains_key("label_id"))
            && !(self.cfg.exclude_entities.is_empty() && self.cfg.exclude_domains.is_empty())
        {
            return Err("Часть устройств исключена из доступа. Укажи entity_id или комнату.".into());
        }
        let wants_resp = a
            .get("return_response")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        self.cache.lock().unwrap().fetched = None;
        if wants_resp {
            let resp = self
                .service_with_response(domain, svc, Value::Object(payload))
                .await
                .map_err(|e| format!("Команда не выполнена: {e}"))?;
            let txt = serde_json::to_string(&resp).unwrap_or_default();
            Ok(format!("Сервис {svc_raw} ответил: {}", clip_str(&txt, 2800)))
        } else {
            self.service(domain, svc, Value::Object(payload))
                .await
                .map_err(|e| format!("Команда не выполнена: {e}"))?;
            Ok(format!("Сервис {svc_raw} выполнен."))
        }
    }

    async fn action_batch(
        &self,
        a: &serde_json::Map<String, Value>,
    ) -> Result<String, String> {
        let items = a
            .get("actions")
            .and_then(Value::as_array)
            .ok_or("Укажи массив actions для batch.")?;
        if items.is_empty() || items.len() > 10 {
            return Err("В batch можно передать от 1 до 10 действий.".into());
        }
        for item in items {
            if item.get("action").and_then(Value::as_str) == Some("batch") {
                return Err("Вложенный batch не поддерживается.".into());
            }
        }
        let results: Vec<String> = self.run_actions(items)
            .await
            .into_iter()
            .enumerate()
            .map(|(idx, res)| format!("{}. {res}", idx + 1))
            .collect();
        Ok(clip_str(&results.join("\n"), 3000))
    }

    async fn run_actions(&self, items: &[Value]) -> Vec<String> {
        enum Action<'a> {
            Other(Value),
            Clean(String, Vec<&'a Room>),
            Error(String),
        }
        let mut actions = Vec::new();
        for mut item in items.iter().cloned() {
            if let Err(e) = normalize_vacuum_start(&mut item) {
                actions.push(Action::Error(e));
                continue;
            }
            if item["action"].as_str().map(str::trim) != Some("clean_room") {
                actions.push(Action::Other(item));
                continue;
            }
            let rooms = match self.resolve_rooms(item.as_object().unwrap()) {
                Ok(rooms) => rooms,
                Err(e) => {
                    actions.push(Action::Error(e));
                    continue;
                }
            };
            for (room, query) in rooms {
                let group = actions.iter_mut().find(|action| {
                    matches!(action, Action::Clean(_, g) if g[0].vacuum == room.vacuum
                        && (!room.vacuum.is_empty() || g[0].entity == room.entity))
                });
                if let Some(Action::Clean(_, group)) = group {
                    if !group.contains(&room) {
                        group.push(room);
                    }
                } else {
                    actions.push(Action::Clean(query, vec![room]));
                }
            }
        }
        futures_util::future::join_all(actions.into_iter().map(|action| async move {
            match action {
                Action::Other(item) => self.control(item).await,
                Action::Clean(query, group) => self.action_clean_room(&group, &query).await.unwrap_or_else(|e| e),
                Action::Error(e) => e,
            }
        })).await
    }
}
