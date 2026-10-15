use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::Value;
use std::{collections::HashMap, fmt};

#[derive(Default)]
pub(crate) struct Message {
    pub(crate) id: Option<String>,
    pub(crate) method_present: bool,
    pub(crate) method: Option<String>,
    pub(crate) params: Params,
    pub(crate) result: ResultData,
    pub(crate) error_present: bool,
}

pub(crate) struct Params {
    pub(crate) ephemeral: Option<bool>,
    pub(crate) thread_source: Option<String>,
    pub(crate) permissions_null: bool,
    pub(crate) thread_id: Option<String>,
    pub(crate) status_type: Option<String>,
    pub(crate) thread: Thread,
    pub(crate) item: Item,
    pub(crate) request_id: Option<String>,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            ephemeral: None,
            thread_source: None,
            permissions_null: true,
            thread_id: None,
            status_type: None,
            thread: Thread::default(),
            item: Item::default(),
            request_id: None,
        }
    }
}

#[derive(Default)]
pub(crate) struct ResultData {
    pub(crate) cwd: Option<String>,
    pub(crate) thread: Thread,
    pub(crate) active_permission_profile: Option<String>,
    pub(crate) network_access: Option<bool>,
    pub(crate) config_default_permissions: Option<String>,
    pub(crate) config_workspace_root_count: usize,
}

#[derive(Default)]
pub(crate) struct Thread {
    pub(crate) id: Option<String>,
    pub(crate) status_type: Option<String>,
    pub(crate) ephemeral: Option<bool>,
    pub(crate) parent_id: Option<String>,
    pub(crate) cwd: Option<String>,
    pub(crate) path: Option<String>,
    pub(crate) turns_nonempty: bool,
    pub(crate) workspace_count: usize,
}

#[derive(Default)]
pub(crate) struct Item {
    pub(crate) item_type: Option<String>,
    pub(crate) id: Option<String>,
    pub(crate) exit_code_number: bool,
    pub(crate) status: Option<String>,
    pub(crate) receiver_thread_ids: Vec<String>,
    pub(crate) agent_statuses: HashMap<String, String>,
}

pub(crate) fn parse(text: &str) -> Result<Message, serde_json::Error> {
    let mut deserializer = serde_json::Deserializer::from_str(text);
    let message = deserializer.deserialize_any(RootVisitor)?;
    deserializer.end()?;
    Ok(message)
}

pub(crate) fn from_value(value: &Value) -> Message {
    let Some(root) = value.as_object() else {
        return Message::default();
    };
    let mut message = Message {
        error_present: root.contains_key("error"),
        ..Message::default()
    };
    if let Some(id) = root.get("id") {
        message.id = Some(json_text(id));
    }
    if root.contains_key("method") {
        message.method_present = true;
        message.method = string_value(root.get("method"));
    }
    message.params = params_from_value(root.get("params"));
    message.result = result_from_value(root.get("result"));
    message
}

fn json_text(value: &Value) -> String {
    serde_json::to_string(value).expect("serde_json::Value serialization is infallible")
}

fn string_value(value: Option<&Value>) -> Option<String> {
    value.and_then(Value::as_str).map(str::to_owned)
}

fn status_value(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_object)
        .and_then(|object| string_value(object.get("type")))
}

// A selected environment remains a context when its root list is sparse.
fn workspace_count_environments(value: Option<&Value>) -> usize {
    value.and_then(Value::as_array).map_or(0, |environments| {
        environments.iter().fold(0, |count, environment| {
            let roots = environment
                .as_object()
                .and_then(|object| object.get("runtimeWorkspaceRoots"))
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            count.saturating_add(roots.max(1))
        })
    })
}

fn thread_from_value(value: Option<&Value>) -> Thread {
    let Some(object) = value.and_then(Value::as_object) else {
        return Thread::default();
    };
    Thread {
        id: string_value(object.get("id")),
        status_type: status_value(object.get("status")),
        ephemeral: object.get("ephemeral").and_then(Value::as_bool),
        parent_id: string_value(object.get("parentThreadId")),
        cwd: string_value(object.get("cwd")),
        path: string_value(object.get("path")),
        turns_nonempty: object
            .get("turns")
            .and_then(Value::as_array)
            .is_some_and(|turns| !turns.is_empty()),
        workspace_count: workspace_count_environments(object.get("environments")),
    }
}

fn item_from_value(value: Option<&Value>) -> Item {
    let Some(object) = value.and_then(Value::as_object) else {
        return Item::default();
    };
    let mut item = Item {
        item_type: string_value(object.get("type")),
        id: string_value(object.get("id")),
        exit_code_number: object.get("exitCode").is_some_and(Value::is_number),
        status: string_value(object.get("status")),
        receiver_thread_ids: object
            .get("receiverThreadIds")
            .and_then(Value::as_array)
            .map(|ids| {
                ids.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default(),
        ..Item::default()
    };
    if let Some(states) = object.get("agentsStates").and_then(Value::as_object) {
        for (id, state) in states {
            if let Some(status) = state
                .as_object()
                .and_then(|state| string_value(state.get("status")))
            {
                item.agent_statuses.insert(id.clone(), status);
            }
        }
    }
    item
}

fn params_from_value(value: Option<&Value>) -> Params {
    let Some(object) = value.and_then(Value::as_object) else {
        return Params {
            permissions_null: true,
            ..Params::default()
        };
    };
    Params {
        ephemeral: object.get("ephemeral").and_then(Value::as_bool),
        thread_source: string_value(object.get("threadSource")),
        permissions_null: object.get("permissions").is_none_or(Value::is_null),
        thread_id: string_value(object.get("threadId")),
        status_type: status_value(object.get("status")),
        thread: thread_from_value(object.get("thread")),
        item: item_from_value(object.get("item")),
        request_id: object.get("requestId").map(json_text),
    }
}

fn result_from_value(value: Option<&Value>) -> ResultData {
    let Some(object) = value.and_then(Value::as_object) else {
        return ResultData::default();
    };
    let (config_default_permissions, config_workspace_root_count) = object
        .get("config")
        .and_then(Value::as_object)
        .map(|config| {
            (
                string_value(config.get("default_permissions")),
                config
                    .get("workspace_roots")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len),
            )
        })
        .unwrap_or_default();
    ResultData {
        cwd: string_value(object.get("cwd")),
        thread: thread_from_value(object.get("thread")),
        active_permission_profile: object
            .get("activePermissionProfile")
            .and_then(Value::as_object)
            .and_then(|permission| string_value(permission.get("id"))),
        network_access: object
            .get("sandbox")
            .and_then(Value::as_object)
            .and_then(|sandbox| sandbox.get("networkAccess"))
            .and_then(Value::as_bool),
        config_default_permissions,
        config_workspace_root_count,
    }
}

// Traverse rather than materialize skipped values so serde_json enforces its normal limits.
struct ValidateAny;
struct ValidateAnyVisitor;
impl<'de> Visitor<'de> for ValidateAnyVisitor {
    type Value = ValidateAny;
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }
    fn visit_bool<E>(self, _: bool) -> Result<ValidateAny, E>
    where
        E: de::Error,
    {
        Ok(ValidateAny)
    }
    fn visit_i64<E>(self, _: i64) -> Result<ValidateAny, E>
    where
        E: de::Error,
    {
        Ok(ValidateAny)
    }
    fn visit_u64<E>(self, _: u64) -> Result<ValidateAny, E>
    where
        E: de::Error,
    {
        Ok(ValidateAny)
    }
    fn visit_f64<E>(self, _: f64) -> Result<ValidateAny, E>
    where
        E: de::Error,
    {
        Ok(ValidateAny)
    }
    fn visit_str<E>(self, _: &str) -> Result<ValidateAny, E>
    where
        E: de::Error,
    {
        Ok(ValidateAny)
    }
    fn visit_none<E>(self) -> Result<ValidateAny, E>
    where
        E: de::Error,
    {
        Ok(ValidateAny)
    }
    fn visit_unit<E>(self) -> Result<ValidateAny, E>
    where
        E: de::Error,
    {
        Ok(ValidateAny)
    }
    fn visit_seq<A>(self, mut seq: A) -> Result<ValidateAny, A::Error>
    where
        A: SeqAccess<'de>,
    {
        while seq.next_element::<ValidateAny>()?.is_some() {}
        Ok(ValidateAny)
    }
    fn visit_map<A>(self, mut map: A) -> Result<ValidateAny, A::Error>
    where
        A: MapAccess<'de>,
    {
        while map.next_entry::<ValidateAny, ValidateAny>()?.is_some() {}
        Ok(ValidateAny)
    }
}
impl<'de> Deserialize<'de> for ValidateAny {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(ValidateAnyVisitor)
    }
}
macro_rules! impl_object_visitor_fallbacks {
    ($value:ty, $default:expr) => {
        fn visit_bool<E>(self, _: bool) -> Result<$value, E>
        where
            E: de::Error,
        {
            Ok($default)
        }
        fn visit_i64<E>(self, _: i64) -> Result<$value, E>
        where
            E: de::Error,
        {
            Ok($default)
        }
        fn visit_u64<E>(self, _: u64) -> Result<$value, E>
        where
            E: de::Error,
        {
            Ok($default)
        }
        fn visit_f64<E>(self, _: f64) -> Result<$value, E>
        where
            E: de::Error,
        {
            Ok($default)
        }
        fn visit_str<E>(self, _: &str) -> Result<$value, E>
        where
            E: de::Error,
        {
            Ok($default)
        }
        fn visit_none<E>(self) -> Result<$value, E>
        where
            E: de::Error,
        {
            Ok($default)
        }
        fn visit_unit<E>(self) -> Result<$value, E>
        where
            E: de::Error,
        {
            Ok($default)
        }
        fn visit_seq<A>(self, mut seq: A) -> Result<$value, A::Error>
        where
            A: SeqAccess<'de>,
        {
            while seq.next_element::<ValidateAny>()?.is_some() {}
            Ok($default)
        }
    };
}

struct RootVisitor;
impl<'de> Visitor<'de> for RootVisitor {
    type Value = Message;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }

    fn visit_map<A>(self, mut map: A) -> Result<Message, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut message = Message::default();
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "id" => message.id = Some(map.next_value::<Value>()?.to_string()),
                "method" => {
                    message.method_present = true;
                    message.method = map.next_value::<StringValue>()?.0;
                }
                "params" => message.params = map.next_value()?,
                "result" => message.result = map.next_value()?,
                "error" => {
                    message.error_present = true;
                    let _: ValidateAny = map.next_value()?;
                }
                _ => {
                    let _: ValidateAny = map.next_value()?;
                }
            }
        }
        Ok(message)
    }

    impl_object_visitor_fallbacks!(Message, Message::default());
}

struct ParamsVisitor;
impl<'de> Visitor<'de> for ParamsVisitor {
    type Value = Params;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }

    fn visit_map<A>(self, mut map: A) -> Result<Params, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut params = Params {
            permissions_null: true,
            ..Params::default()
        };
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "ephemeral" => params.ephemeral = map.next_value::<BoolValue>()?.0,
                "threadSource" => params.thread_source = map.next_value::<StringValue>()?.0,
                "permissions" => {
                    params.permissions_null = map.next_value::<NullValue>()?.0;
                }
                "threadId" => params.thread_id = map.next_value::<StringValue>()?.0,
                "status" => params.status_type = map.next_value::<StatusData>()?.status_type,
                "thread" => params.thread = map.next_value()?,
                "item" => params.item = map.next_value()?,
                "requestId" => params.request_id = Some(map.next_value::<Value>()?.to_string()),
                _ => {
                    let _: ValidateAny = map.next_value()?;
                }
            }
        }
        Ok(params)
    }

    impl_object_visitor_fallbacks!(
        Params,
        Params {
            permissions_null: true,
            ..Params::default()
        }
    );
}
impl<'de> Deserialize<'de> for Params {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(ParamsVisitor)
    }
}

// Keep preflight config metadata without owning the otherwise ignored body.
#[derive(Default)]
struct ConfigData {
    default_permissions: Option<String>,
    workspace_root_count: usize,
}

struct ConfigDataVisitor;
impl<'de> Visitor<'de> for ConfigDataVisitor {
    type Value = ConfigData;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }

    fn visit_map<A>(self, mut map: A) -> Result<ConfigData, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut config = ConfigData::default();
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "default_permissions" => {
                    config.default_permissions = map.next_value::<StringValue>()?.0;
                }
                "workspace_roots" => {
                    config.workspace_root_count = map.next_value::<ArrayLen>()?.0;
                }
                _ => {
                    let _: ValidateAny = map.next_value()?;
                }
            }
        }
        Ok(config)
    }

    impl_object_visitor_fallbacks!(ConfigData, ConfigData::default());
}

impl<'de> Deserialize<'de> for ConfigData {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(ConfigDataVisitor)
    }
}

struct ResultVisitor;
impl<'de> Visitor<'de> for ResultVisitor {
    type Value = ResultData;
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }
    fn visit_map<A>(self, mut map: A) -> Result<ResultData, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut result = ResultData::default();
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "cwd" => result.cwd = map.next_value::<StringValue>()?.0,
                "thread" => result.thread = map.next_value()?,
                "activePermissionProfile" => {
                    result.active_permission_profile = map.next_value::<Permission>()?.id;
                }
                "sandbox" => result.network_access = map.next_value::<Sandbox>()?.network_access,
                "config" => {
                    let config = map.next_value::<ConfigData>()?;
                    result.config_default_permissions = config.default_permissions;
                    result.config_workspace_root_count = config.workspace_root_count;
                }
                _ => {
                    let _: ValidateAny = map.next_value()?;
                }
            }
        }
        Ok(result)
    }
    impl_object_visitor_fallbacks!(ResultData, ResultData::default());
}
impl<'de> Deserialize<'de> for ResultData {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(ResultVisitor)
    }
}

#[derive(Default)]
struct WorkspaceEnvironment {
    workspace_count: usize,
}

struct WorkspaceEnvironmentVisitor;
impl<'de> Visitor<'de> for WorkspaceEnvironmentVisitor {
    type Value = WorkspaceEnvironment;
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a workspace environment")
    }
    fn visit_map<A>(self, mut map: A) -> Result<WorkspaceEnvironment, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut environment = WorkspaceEnvironment::default();
        while let Some(key) = map.next_key::<String>()? {
            if key == "runtimeWorkspaceRoots" {
                environment.workspace_count = map.next_value::<ArrayLen>()?.0;
            } else {
                let _: ValidateAny = map.next_value()?;
            }
        }
        Ok(environment)
    }
    impl_object_visitor_fallbacks!(WorkspaceEnvironment, WorkspaceEnvironment::default());
}
impl<'de> Deserialize<'de> for WorkspaceEnvironment {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(WorkspaceEnvironmentVisitor)
    }
}

struct Environments(usize);
struct EnvironmentsVisitor;
impl<'de> Visitor<'de> for EnvironmentsVisitor {
    type Value = Environments;
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("an environments array")
    }
    fn visit_seq<A>(self, mut seq: A) -> Result<Environments, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let mut count = 0usize;
        while let Some(environment) = seq.next_element::<WorkspaceEnvironment>()? {
            count = count.saturating_add(environment.workspace_count.max(1));
        }
        Ok(Environments(count))
    }
    fn visit_bool<E>(self, _: bool) -> Result<Environments, E>
    where
        E: de::Error,
    {
        Ok(Environments(0))
    }
    fn visit_i64<E>(self, _: i64) -> Result<Environments, E>
    where
        E: de::Error,
    {
        Ok(Environments(0))
    }
    fn visit_u64<E>(self, _: u64) -> Result<Environments, E>
    where
        E: de::Error,
    {
        Ok(Environments(0))
    }
    fn visit_f64<E>(self, _: f64) -> Result<Environments, E>
    where
        E: de::Error,
    {
        Ok(Environments(0))
    }
    fn visit_str<E>(self, _: &str) -> Result<Environments, E>
    where
        E: de::Error,
    {
        Ok(Environments(0))
    }
    fn visit_none<E>(self) -> Result<Environments, E>
    where
        E: de::Error,
    {
        Ok(Environments(0))
    }
    fn visit_unit<E>(self) -> Result<Environments, E>
    where
        E: de::Error,
    {
        Ok(Environments(0))
    }
    fn visit_map<A>(self, mut map: A) -> Result<Environments, A::Error>
    where
        A: MapAccess<'de>,
    {
        while map.next_entry::<ValidateAny, ValidateAny>()?.is_some() {}
        Ok(Environments(0))
    }
}
impl<'de> Deserialize<'de> for Environments {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(EnvironmentsVisitor)
    }
}

struct ThreadVisitor;
impl<'de> Visitor<'de> for ThreadVisitor {
    type Value = Thread;
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }
    fn visit_map<A>(self, mut map: A) -> Result<Thread, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut thread = Thread::default();
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "id" => thread.id = map.next_value::<StringValue>()?.0,
                "status" => thread.status_type = map.next_value::<StatusData>()?.status_type,
                "ephemeral" => thread.ephemeral = map.next_value::<BoolValue>()?.0,
                "parentThreadId" => thread.parent_id = map.next_value::<StringValue>()?.0,
                "cwd" => thread.cwd = map.next_value::<StringValue>()?.0,
                "path" => thread.path = map.next_value::<StringValue>()?.0,
                "turns" => thread.turns_nonempty = map.next_value::<Nonempty>()?.0,
                "environments" => {
                    thread.workspace_count = map.next_value::<Environments>()?.0;
                }
                _ => {
                    let _: ValidateAny = map.next_value()?;
                }
            }
        }
        Ok(thread)
    }
    impl_object_visitor_fallbacks!(Thread, Thread::default());
}
impl<'de> Deserialize<'de> for Thread {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(ThreadVisitor)
    }
}

struct StatusData {
    status_type: Option<String>,
}
struct StatusVisitor;
impl<'de> Visitor<'de> for StatusVisitor {
    type Value = StatusData;
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }
    fn visit_map<A>(self, mut map: A) -> Result<StatusData, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut status = StatusData { status_type: None };
        while let Some(key) = map.next_key::<String>()? {
            if key == "type" {
                status.status_type = map.next_value::<StringValue>()?.0;
            } else {
                let _: ValidateAny = map.next_value()?;
            }
        }
        Ok(status)
    }
    impl_object_visitor_fallbacks!(StatusData, StatusData { status_type: None });
}
impl<'de> Deserialize<'de> for StatusData {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(StatusVisitor)
    }
}

struct ItemVisitor;
impl<'de> Visitor<'de> for ItemVisitor {
    type Value = Item;
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }
    fn visit_map<A>(self, mut map: A) -> Result<Item, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut item = Item::default();
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "type" => item.item_type = map.next_value::<StringValue>()?.0,
                "id" => item.id = map.next_value::<StringValue>()?.0,
                "exitCode" => item.exit_code_number = map.next_value::<NumberValue>()?.0,
                "status" => item.status = map.next_value::<StringValue>()?.0,
                "receiverThreadIds" => item.receiver_thread_ids = map.next_value::<Strings>()?.0,
                "agentsStates" => item.agent_statuses = map.next_value::<AgentStates>()?.0,
                _ => {
                    let _: ValidateAny = map.next_value()?;
                }
            }
        }
        Ok(item)
    }
    impl_object_visitor_fallbacks!(Item, Item::default());
}
impl<'de> Deserialize<'de> for Item {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(ItemVisitor)
    }
}

struct PermissionVisitor;
struct Permission {
    id: Option<String>,
}
impl<'de> Visitor<'de> for PermissionVisitor {
    type Value = Permission;
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }
    fn visit_map<A>(self, mut map: A) -> Result<Permission, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut result = Permission { id: None };
        while let Some(key) = map.next_key::<String>()? {
            if key == "id" {
                result.id = map.next_value::<StringValue>()?.0;
            } else {
                let _: ValidateAny = map.next_value()?;
            }
        }
        Ok(result)
    }
    impl_object_visitor_fallbacks!(Permission, Permission { id: None });
}
impl<'de> Deserialize<'de> for Permission {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(PermissionVisitor)
    }
}

struct SandboxVisitor;
struct Sandbox {
    network_access: Option<bool>,
}
impl<'de> Visitor<'de> for SandboxVisitor {
    type Value = Sandbox;
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }
    fn visit_map<A>(self, mut map: A) -> Result<Sandbox, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut result = Sandbox {
            network_access: None,
        };
        while let Some(key) = map.next_key::<String>()? {
            if key == "networkAccess" {
                result.network_access = map.next_value::<BoolValue>()?.0;
            } else {
                let _: ValidateAny = map.next_value()?;
            }
        }
        Ok(result)
    }
    impl_object_visitor_fallbacks!(
        Sandbox,
        Sandbox {
            network_access: None,
        }
    );
}
impl<'de> Deserialize<'de> for Sandbox {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(SandboxVisitor)
    }
}

struct Strings(Vec<String>);
struct StringsVisitor;
impl<'de> Visitor<'de> for StringsVisitor {
    type Value = Strings;
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON array")
    }
    fn visit_seq<A>(self, mut seq: A) -> Result<Strings, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let mut values = Vec::new();
        while let Some(value) = seq.next_element::<StringValue>()? {
            if let Some(value) = value.0 {
                values.push(value);
            }
        }
        Ok(Strings(values))
    }
    fn visit_map<A>(self, mut map: A) -> Result<Strings, A::Error>
    where
        A: MapAccess<'de>,
    {
        while map.next_entry::<ValidateAny, ValidateAny>()?.is_some() {}
        Ok(Strings(Vec::new()))
    }
    fn visit_bool<E>(self, _: bool) -> Result<Strings, E>
    where
        E: de::Error,
    {
        Ok(Strings(Vec::new()))
    }
    fn visit_i64<E>(self, _: i64) -> Result<Strings, E>
    where
        E: de::Error,
    {
        Ok(Strings(Vec::new()))
    }
    fn visit_u64<E>(self, _: u64) -> Result<Strings, E>
    where
        E: de::Error,
    {
        Ok(Strings(Vec::new()))
    }
    fn visit_f64<E>(self, _: f64) -> Result<Strings, E>
    where
        E: de::Error,
    {
        Ok(Strings(Vec::new()))
    }
    fn visit_str<E>(self, _: &str) -> Result<Strings, E>
    where
        E: de::Error,
    {
        Ok(Strings(Vec::new()))
    }
    fn visit_none<E>(self) -> Result<Strings, E>
    where
        E: de::Error,
    {
        Ok(Strings(Vec::new()))
    }
    fn visit_unit<E>(self) -> Result<Strings, E>
    where
        E: de::Error,
    {
        Ok(Strings(Vec::new()))
    }
}
impl<'de> Deserialize<'de> for Strings {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(StringsVisitor)
    }
}

struct AgentStates(HashMap<String, String>);
struct AgentStatesVisitor;
impl<'de> Visitor<'de> for AgentStatesVisitor {
    type Value = AgentStates;
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON object")
    }
    fn visit_map<A>(self, mut map: A) -> Result<AgentStates, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut values = HashMap::new();
        while let Some(key) = map.next_key::<String>()? {
            let value = map.next_value::<AgentStatus>()?;
            if let Some(value) = value.status {
                values.insert(key, value);
            } else {
                values.remove(&key);
            }
        }
        Ok(AgentStates(values))
    }
    impl_object_visitor_fallbacks!(AgentStates, AgentStates(HashMap::new()));
}
impl<'de> Deserialize<'de> for AgentStates {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(AgentStatesVisitor)
    }
}
struct AgentStatusVisitor;
struct AgentStatus {
    status: Option<String>,
}
impl<'de> Visitor<'de> for AgentStatusVisitor {
    type Value = AgentStatus;
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }
    fn visit_map<A>(self, mut map: A) -> Result<AgentStatus, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut result = AgentStatus { status: None };
        while let Some(key) = map.next_key::<String>()? {
            if key == "status" {
                result.status = map.next_value::<StringValue>()?.0;
            } else {
                let _: ValidateAny = map.next_value()?;
            }
        }
        Ok(result)
    }
    impl_object_visitor_fallbacks!(AgentStatus, AgentStatus { status: None });
}
impl<'de> Deserialize<'de> for AgentStatus {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(AgentStatusVisitor)
    }
}

struct BoolValue(Option<bool>);
struct BoolValueVisitor;
impl<'de> Visitor<'de> for BoolValueVisitor {
    type Value = BoolValue;
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }
    fn visit_bool<E>(self, value: bool) -> Result<BoolValue, E>
    where
        E: de::Error,
    {
        Ok(BoolValue(Some(value)))
    }
    fn visit_map<A>(self, mut map: A) -> Result<BoolValue, A::Error>
    where
        A: MapAccess<'de>,
    {
        while map.next_entry::<ValidateAny, ValidateAny>()?.is_some() {}
        Ok(BoolValue(None))
    }
    fn visit_seq<A>(self, mut seq: A) -> Result<BoolValue, A::Error>
    where
        A: SeqAccess<'de>,
    {
        while seq.next_element::<ValidateAny>()?.is_some() {}
        Ok(BoolValue(None))
    }
    fn visit_i64<E>(self, _: i64) -> Result<BoolValue, E>
    where
        E: de::Error,
    {
        Ok(BoolValue(None))
    }
    fn visit_u64<E>(self, _: u64) -> Result<BoolValue, E>
    where
        E: de::Error,
    {
        Ok(BoolValue(None))
    }
    fn visit_f64<E>(self, _: f64) -> Result<BoolValue, E>
    where
        E: de::Error,
    {
        Ok(BoolValue(None))
    }
    fn visit_str<E>(self, _: &str) -> Result<BoolValue, E>
    where
        E: de::Error,
    {
        Ok(BoolValue(None))
    }
    fn visit_none<E>(self) -> Result<BoolValue, E>
    where
        E: de::Error,
    {
        Ok(BoolValue(None))
    }
    fn visit_unit<E>(self) -> Result<BoolValue, E>
    where
        E: de::Error,
    {
        Ok(BoolValue(None))
    }
}
impl<'de> Deserialize<'de> for BoolValue {
    fn deserialize<D>(d: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        d.deserialize_any(BoolValueVisitor)
    }
}

struct NullValue(bool);
struct NullValueVisitor;
impl<'de> Visitor<'de> for NullValueVisitor {
    type Value = NullValue;
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }
    fn visit_unit<E>(self) -> Result<NullValue, E>
    where
        E: de::Error,
    {
        Ok(NullValue(true))
    }
    fn visit_none<E>(self) -> Result<NullValue, E>
    where
        E: de::Error,
    {
        Ok(NullValue(true))
    }
    fn visit_map<A>(self, mut map: A) -> Result<NullValue, A::Error>
    where
        A: MapAccess<'de>,
    {
        while map.next_entry::<ValidateAny, ValidateAny>()?.is_some() {}
        Ok(NullValue(false))
    }
    fn visit_seq<A>(self, mut seq: A) -> Result<NullValue, A::Error>
    where
        A: SeqAccess<'de>,
    {
        while seq.next_element::<ValidateAny>()?.is_some() {}
        Ok(NullValue(false))
    }
    fn visit_bool<E>(self, _: bool) -> Result<NullValue, E>
    where
        E: de::Error,
    {
        Ok(NullValue(false))
    }
    fn visit_i64<E>(self, _: i64) -> Result<NullValue, E>
    where
        E: de::Error,
    {
        Ok(NullValue(false))
    }
    fn visit_u64<E>(self, _: u64) -> Result<NullValue, E>
    where
        E: de::Error,
    {
        Ok(NullValue(false))
    }
    fn visit_f64<E>(self, _: f64) -> Result<NullValue, E>
    where
        E: de::Error,
    {
        Ok(NullValue(false))
    }
    fn visit_str<E>(self, _: &str) -> Result<NullValue, E>
    where
        E: de::Error,
    {
        Ok(NullValue(false))
    }
}
impl<'de> Deserialize<'de> for NullValue {
    fn deserialize<D>(d: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        d.deserialize_any(NullValueVisitor)
    }
}

struct NumberValue(bool);
struct NumberValueVisitor;
impl<'de> Visitor<'de> for NumberValueVisitor {
    type Value = NumberValue;
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }
    fn visit_i64<E>(self, _: i64) -> Result<NumberValue, E>
    where
        E: de::Error,
    {
        Ok(NumberValue(true))
    }
    fn visit_u64<E>(self, _: u64) -> Result<NumberValue, E>
    where
        E: de::Error,
    {
        Ok(NumberValue(true))
    }
    fn visit_f64<E>(self, _: f64) -> Result<NumberValue, E>
    where
        E: de::Error,
    {
        Ok(NumberValue(true))
    }
    fn visit_map<A>(self, mut map: A) -> Result<NumberValue, A::Error>
    where
        A: MapAccess<'de>,
    {
        while map.next_entry::<ValidateAny, ValidateAny>()?.is_some() {}
        Ok(NumberValue(false))
    }
    fn visit_seq<A>(self, mut seq: A) -> Result<NumberValue, A::Error>
    where
        A: SeqAccess<'de>,
    {
        while seq.next_element::<ValidateAny>()?.is_some() {}
        Ok(NumberValue(false))
    }
    fn visit_bool<E>(self, _: bool) -> Result<NumberValue, E>
    where
        E: de::Error,
    {
        Ok(NumberValue(false))
    }
    fn visit_str<E>(self, _: &str) -> Result<NumberValue, E>
    where
        E: de::Error,
    {
        Ok(NumberValue(false))
    }
    fn visit_none<E>(self) -> Result<NumberValue, E>
    where
        E: de::Error,
    {
        Ok(NumberValue(false))
    }
    fn visit_unit<E>(self) -> Result<NumberValue, E>
    where
        E: de::Error,
    {
        Ok(NumberValue(false))
    }
}
impl<'de> Deserialize<'de> for NumberValue {
    fn deserialize<D>(d: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        d.deserialize_any(NumberValueVisitor)
    }
}

struct StringValue(Option<String>);
struct StringValueVisitor;
impl<'de> Visitor<'de> for StringValueVisitor {
    type Value = StringValue;
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }
    fn visit_str<E>(self, value: &str) -> Result<StringValue, E>
    where
        E: de::Error,
    {
        Ok(StringValue(Some(value.into())))
    }
    fn visit_map<A>(self, mut map: A) -> Result<StringValue, A::Error>
    where
        A: MapAccess<'de>,
    {
        while map.next_entry::<ValidateAny, ValidateAny>()?.is_some() {}
        Ok(StringValue(None))
    }
    fn visit_seq<A>(self, mut seq: A) -> Result<StringValue, A::Error>
    where
        A: SeqAccess<'de>,
    {
        while seq.next_element::<ValidateAny>()?.is_some() {}
        Ok(StringValue(None))
    }
    fn visit_bool<E>(self, _: bool) -> Result<StringValue, E>
    where
        E: de::Error,
    {
        Ok(StringValue(None))
    }
    fn visit_i64<E>(self, _: i64) -> Result<StringValue, E>
    where
        E: de::Error,
    {
        Ok(StringValue(None))
    }
    fn visit_u64<E>(self, _: u64) -> Result<StringValue, E>
    where
        E: de::Error,
    {
        Ok(StringValue(None))
    }
    fn visit_f64<E>(self, _: f64) -> Result<StringValue, E>
    where
        E: de::Error,
    {
        Ok(StringValue(None))
    }
    fn visit_none<E>(self) -> Result<StringValue, E>
    where
        E: de::Error,
    {
        Ok(StringValue(None))
    }
    fn visit_unit<E>(self) -> Result<StringValue, E>
    where
        E: de::Error,
    {
        Ok(StringValue(None))
    }
}
impl<'de> Deserialize<'de> for StringValue {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(StringValueVisitor)
    }
}

struct ArrayLen(usize);
struct LenVisitor;
impl<'de> Visitor<'de> for LenVisitor {
    type Value = ArrayLen;
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON array")
    }
    fn visit_seq<A>(self, mut seq: A) -> Result<ArrayLen, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let mut count: usize = 0;
        while seq.next_element::<ValidateAny>()?.is_some() {
            count = count.saturating_add(1);
        }
        Ok(ArrayLen(count))
    }
    fn visit_map<A>(self, mut map: A) -> Result<ArrayLen, A::Error>
    where
        A: MapAccess<'de>,
    {
        while map.next_entry::<ValidateAny, ValidateAny>()?.is_some() {}
        Ok(ArrayLen(0))
    }
    fn visit_bool<E>(self, _: bool) -> Result<ArrayLen, E>
    where
        E: de::Error,
    {
        Ok(ArrayLen(0))
    }
    fn visit_i64<E>(self, _: i64) -> Result<ArrayLen, E>
    where
        E: de::Error,
    {
        Ok(ArrayLen(0))
    }
    fn visit_u64<E>(self, _: u64) -> Result<ArrayLen, E>
    where
        E: de::Error,
    {
        Ok(ArrayLen(0))
    }
    fn visit_f64<E>(self, _: f64) -> Result<ArrayLen, E>
    where
        E: de::Error,
    {
        Ok(ArrayLen(0))
    }
    fn visit_str<E>(self, _: &str) -> Result<ArrayLen, E>
    where
        E: de::Error,
    {
        Ok(ArrayLen(0))
    }
    fn visit_none<E>(self) -> Result<ArrayLen, E>
    where
        E: de::Error,
    {
        Ok(ArrayLen(0))
    }
    fn visit_unit<E>(self) -> Result<ArrayLen, E>
    where
        E: de::Error,
    {
        Ok(ArrayLen(0))
    }
}
impl<'de> Deserialize<'de> for ArrayLen {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(LenVisitor)
    }
}
struct Nonempty(bool);
struct NonemptyVisitor;
impl<'de> Visitor<'de> for NonemptyVisitor {
    type Value = Nonempty;
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON array")
    }
    fn visit_seq<A>(self, mut seq: A) -> Result<Nonempty, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let nonempty = seq.next_element::<ValidateAny>()?.is_some();
        while seq.next_element::<ValidateAny>()?.is_some() {}
        Ok(Nonempty(nonempty))
    }
    fn visit_map<A>(self, mut map: A) -> Result<Nonempty, A::Error>
    where
        A: MapAccess<'de>,
    {
        while map.next_entry::<ValidateAny, ValidateAny>()?.is_some() {}
        Ok(Nonempty(false))
    }
    fn visit_bool<E>(self, _: bool) -> Result<Nonempty, E>
    where
        E: de::Error,
    {
        Ok(Nonempty(false))
    }
    fn visit_i64<E>(self, _: i64) -> Result<Nonempty, E>
    where
        E: de::Error,
    {
        Ok(Nonempty(false))
    }
    fn visit_u64<E>(self, _: u64) -> Result<Nonempty, E>
    where
        E: de::Error,
    {
        Ok(Nonempty(false))
    }
    fn visit_f64<E>(self, _: f64) -> Result<Nonempty, E>
    where
        E: de::Error,
    {
        Ok(Nonempty(false))
    }
    fn visit_str<E>(self, _: &str) -> Result<Nonempty, E>
    where
        E: de::Error,
    {
        Ok(Nonempty(false))
    }
    fn visit_none<E>(self) -> Result<Nonempty, E>
    where
        E: de::Error,
    {
        Ok(Nonempty(false))
    }
    fn visit_unit<E>(self) -> Result<Nonempty, E>
    where
        E: de::Error,
    {
        Ok(Nonempty(false))
    }
}
impl<'de> Deserialize<'de> for Nonempty {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(NonemptyVisitor)
    }
}

#[derive(Clone, Copy)]
struct FieldSpan {
    value_start: usize,
    value_end: usize,
    null: bool,
}

fn whitespace(bytes: &[u8], mut index: usize) -> usize {
    while bytes
        .get(index)
        .is_some_and(|byte| byte.is_ascii_whitespace())
    {
        index += 1;
    }
    index
}

fn string_end(bytes: &[u8], mut index: usize) -> Option<usize> {
    if bytes.get(index) != Some(&b'"') {
        return None;
    }
    index += 1;
    while let Some(byte) = bytes.get(index) {
        match byte {
            b'\\' => index += 2,
            b'"' => return Some(index + 1),
            _ => index += 1,
        }
    }
    None
}

fn container_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut index = start;
    let mut string = false;
    while let Some(byte) = bytes.get(index) {
        if string {
            match byte {
                b'\\' => index += 2,
                b'"' => {
                    string = false;
                    index += 1;
                }
                _ => index += 1,
            }
            continue;
        }
        match byte {
            b'"' => {
                string = true;
                index += 1;
            }
            b'{' | b'[' => {
                depth += 1;
                index += 1;
            }
            b'}' | b']' => {
                depth = depth.checked_sub(1)?;
                index += 1;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => index += 1,
        }
    }
    None
}

fn value_end(bytes: &[u8], start: usize) -> Option<usize> {
    match bytes.get(start) {
        Some(b'"') => string_end(bytes, start),
        Some(b'{' | b'[') => container_end(bytes, start),
        Some(_) => {
            let mut index = start;
            while !matches!(bytes.get(index), Some(b',' | b'}' | b']') | None) {
                index += 1;
            }
            while index > start
                && bytes
                    .get(index - 1)
                    .is_some_and(|byte| byte.is_ascii_whitespace())
            {
                index -= 1;
            }
            Some(index)
        }
        None => None,
    }
}

#[derive(Clone, Copy)]
struct RootSpan {
    params: Option<FieldSpan>,
    end: usize,
    has_field: bool,
}

fn params_span(text: &str) -> Option<RootSpan> {
    let bytes = text.as_bytes();
    let mut index = whitespace(bytes, 0);
    if bytes.get(index) != Some(&b'{') {
        return None;
    }
    index += 1;
    let mut params = None;
    let mut has_field = false;
    loop {
        index = whitespace(bytes, index);
        if bytes.get(index) == Some(&b'}') {
            return Some(RootSpan {
                params,
                end: index + 1,
                has_field,
            });
        }
        let key_start = index;
        let key_end = string_end(bytes, key_start)?;
        let key: String = serde_json::from_str(&text[key_start..key_end]).ok()?;
        index = whitespace(bytes, key_end);
        if bytes.get(index) != Some(&b':') {
            return None;
        }
        let value_start = whitespace(bytes, index + 1);
        let value_end = value_end(bytes, value_start)?;
        has_field = true;
        if key == "params" {
            params = Some(FieldSpan {
                value_start,
                value_end,
                null: text[value_start..value_end].trim() == "null",
            });
        }
        index = whitespace(bytes, value_end);
        match bytes.get(index) {
            Some(b',') => index += 1,
            Some(b'}') => {
                return Some(RootSpan {
                    params,
                    end: index + 1,
                    has_field,
                });
            }
            _ => return None,
        }
    }
}

fn params_fields(
    text: &str,
    start: usize,
    end: usize,
) -> Option<(Option<FieldSpan>, Option<FieldSpan>, bool)> {
    let bytes = text.as_bytes();
    let mut index = whitespace(bytes, start + 1);
    let mut permissions = None;
    let mut sandbox = None;
    let mut has_field = false;
    loop {
        index = whitespace(bytes, index);
        if index + 1 == end {
            break;
        }
        let key_start = index;
        let key_end = string_end(bytes, key_start)?;
        let key: String = serde_json::from_str(&text[key_start..key_end]).ok()?;
        index = whitespace(bytes, key_end);
        if bytes.get(index) != Some(&b':') {
            return None;
        }
        let value_start = whitespace(bytes, index + 1);
        let value_end = value_end(bytes, value_start)?;
        has_field = true;
        let span = FieldSpan {
            value_start,
            value_end,
            null: text[value_start..value_end].trim() == "null",
        };
        match key.as_str() {
            "permissions" => permissions = Some(span),
            "sandbox" => sandbox = Some(span),
            _ => {}
        }
        index = whitespace(bytes, value_end);
        match bytes.get(index) {
            Some(b',') => index += 1,
            Some(b'}') if index + 1 == end => break,
            _ => return None,
        }
    }
    Some((permissions, sandbox, has_field))
}

pub(crate) fn rewrite_permissions(text: &str, profile: &str) -> Option<String> {
    let root = params_span(text)?;
    let replacement = serde_json::to_string(profile).ok()?;
    let params = root.params;
    let params_payload = format!(r#"{{"permissions":{},"sandbox":null}}"#, replacement);
    let Some(params) = params else {
        let mut output = String::with_capacity(text.len() + params_payload.len() + 10);
        output.push_str(&text[..root.end - 1]);
        if root.has_field {
            output.push(',');
        }
        output.push_str(r#""params":"#);
        output.push_str(&params_payload);
        output.push_str(&text[root.end - 1..]);
        return Some(output);
    };
    if text.as_bytes().get(params.value_start) != Some(&b'{') {
        let mut output = String::with_capacity(text.len() + params_payload.len());
        output.push_str(&text[..params.value_start]);
        output.push_str(&params_payload);
        output.push_str(&text[params.value_end..]);
        return Some(output);
    }

    let (permissions, sandbox, has_field) =
        params_fields(text, params.value_start, params.value_end)?;
    if permissions.is_some_and(|field| !field.null) {
        return None;
    }
    let mut replacements = Vec::new();
    if let Some(field) = permissions {
        replacements.push((field.value_start, field.value_end, replacement.clone()));
    }
    if let Some(field) = sandbox {
        replacements.push((field.value_start, field.value_end, "null".into()));
    }
    replacements.sort_unstable_by_key(|replacement| replacement.0);
    let mut output = String::with_capacity(text.len() + replacement.len() + 32);
    let mut cursor = 0;
    for (from, to, value) in replacements {
        output.push_str(&text[cursor..from]);
        output.push_str(&value);
        cursor = to;
    }
    output.push_str(&text[cursor..params.value_end - 1]);
    let mut additions = Vec::new();
    if permissions.is_none() {
        additions.push(format!(r#""permissions":{}"#, replacement));
    }
    if sandbox.is_none() {
        additions.push(r#""sandbox":null"#.into());
    }
    if !additions.is_empty() {
        if has_field {
            output.push(',');
        }
        output.push_str(&additions.join(","));
    }
    output.push_str(&text[params.value_end - 1..]);
    Some(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selective_parser_keeps_duplicate_last_values_and_ignores_large_unknowns() {
        let text = format!(
            r#"{{"junk":[{}0],"method":null,"method":"turn/completed","params":{{"threadId":7,"threadId":"t"}}}}"#,
            "0,".repeat(10000)
        );
        let message = parse(&text).unwrap();
        assert_eq!(message.method.as_deref(), Some("turn/completed"));
        assert_eq!(message.params.thread_id.as_deref(), Some("t"));
    }

    #[test]
    fn malformed_trailing_json_is_rejected() {
        assert!(parse(r#"{"method":"turn/completed"} trailing"#).is_err());
    }
    #[test]
    fn explicit_null_method_remains_present() {
        let message = parse(r#"{"id":null,"method":null}"#).unwrap();
        assert!(message.method_present);
        assert_eq!(message.method, None);
        assert_eq!(message.id.as_deref(), Some("null"));
    }
    #[test]
    fn ignored_body_acceptance_matches_serde_json_value() {
        // Root plus 126 nested arrays is 127 containers; one more exceeds serde_json's limit.
        const DEPTH_126: &str = concat!(
            r#"{"ignored":"#,
            r#"[[[[[[[[[[[[[[[["#,
            r#"[[[[[[[[[[[[[[[["#,
            r#"[[[[[[[[[[[[[[[["#,
            r#"[[[[[[[[[[[[[[[["#,
            r#"[[[[[[[[[[[[[[[["#,
            r#"[[[[[[[[[[[[[[[["#,
            r#"[[[[[[[[[[[[[[[["#,
            r#"[[[[[[[[[[[[[["#,
            r#"]]]]]]]]]]]]]]]]"#,
            r#"]]]]]]]]]]]]]]]]"#,
            r#"]]]]]]]]]]]]]]]]"#,
            r#"]]]]]]]]]]]]]]]]"#,
            r#"]]]]]]]]]]]]]]]]"#,
            r#"]]]]]]]]]]]]]]]]"#,
            r#"]]]]]]]]]]]]]]]]"#,
            r#"]]]]]]]]]]]]]]}"#,
        );
        const DEPTH_127: &str = concat!(
            r#"{"ignored":"#,
            r#"[[[[[[[[[[[[[[[["#,
            r#"[[[[[[[[[[[[[[[["#,
            r#"[[[[[[[[[[[[[[[["#,
            r#"[[[[[[[[[[[[[[[["#,
            r#"[[[[[[[[[[[[[[[["#,
            r#"[[[[[[[[[[[[[[[["#,
            r#"[[[[[[[[[[[[[[[["#,
            r#"[[[[[[[[[[[[[[["#,
            r#"]]]]]]]]]]]]]]]]"#,
            r#"]]]]]]]]]]]]]]]]"#,
            r#"]]]]]]]]]]]]]]]]"#,
            r#"]]]]]]]]]]]]]]]]"#,
            r#"]]]]]]]]]]]]]]]]"#,
            r#"]]]]]]]]]]]]]]]]"#,
            r#"]]]]]]]]]]]]]]]]"#,
            r#"]]]]]]]]]]]]]]]"#,
        );
        let fixtures = [
            ("ignored depth below limit", DEPTH_126, true),
            ("ignored depth over limit", DEPTH_127, false),
            (
                "ignored lone leading surrogate",
                r#"{"ignored":"\uD800"}"#,
                false,
            ),
            (
                "ignored trailing surrogate",
                r#"{"ignored":"\uDC00"}"#,
                false,
            ),
            ("ignored numeric overflow", r#"{"ignored":1e400}"#, false),
            (
                "wrong-typed nested ignored objects",
                r#"{"params":{"thread":{"status":{"type":{"nested":true}},"turns":{"nested":{"wrong":[null]}}}}}"#,
                true,
            ),
            ("trailing garbage", r#"{"ignored":null} trailing"#, false),
            (
                "duplicate keys",
                r#"{"method":"first","method":"second"}"#,
                true,
            ),
            ("scalar null root", "null", true),
            ("scalar boolean root", "true", true),
            ("scalar number root", "-1", true),
            ("scalar string root", r#""root""#, true),
        ];
        for (label, text, expected) in fixtures {
            let value_accepts = serde_json::from_str::<Value>(text).is_ok();
            let parser_accepts = parse(text).is_ok();
            assert_eq!(value_accepts, expected, "{label}: serde_json::Value");
            assert_eq!(parser_accepts, expected, "{label}: selective parser");
            assert_eq!(parser_accepts, value_accepts, "{label}: parser differs");
        }
    }

    #[test]
    fn permission_rewrite_injects_missing_and_null_params() {
        let cases = [
            (
                r#"{"unknown":1,"method":"thread/start"}"#,
                r#"{"unknown":1,"method":"thread/start","params":{"permissions":"workspace_write","sandbox":null}}"#,
            ),
            (
                r#"{"unknown":1,"method":"thread/start","params":null}"#,
                r#"{"unknown":1,"method":"thread/start","params":{"permissions":"workspace_write","sandbox":null}}"#,
            ),
        ];
        for (input, expected) in cases {
            let output = rewrite_permissions(input, "workspace_write").unwrap();
            assert_eq!(output, expected);
            assert!(!parse(&output).unwrap().params.permissions_null);
        }
    }

    #[test]
    fn permission_rewrite_preserves_escaped_keys_and_last_duplicate_params() {
        let input = r#"{"before":1,"\u0070arams":{"\u0070ermissions":null,"\u0073andbox":{"keep":true}},"params":null,"after":2}"#;
        let output = rewrite_permissions(input, "workspace_write").unwrap();
        assert_eq!(
            output,
            r#"{"before":1,"\u0070arams":{"\u0070ermissions":null,"\u0073andbox":{"keep":true}},"params":{"permissions":"workspace_write","sandbox":null},"after":2}"#
        );
        assert!(!parse(&output).unwrap().params.permissions_null);
    }
}
