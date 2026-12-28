//! `contract/openapi.yaml`, embarqué à la compilation : liste des opérations et validation des entrées.

use std::collections::HashMap;
use std::sync::Arc;

use axum::http::Method;
use jsonschema::error::ValidationErrorKind as Kind;
use jsonschema::{ValidationError, Validator};
use serde_json::{Map, Value};
use thiserror::Error;

use crate::problem::{FieldError, Problem};

const DOCUMENT: &str = include_str!(concat!(env!("OUT_DIR"), "/openapi.json"));
const METHODS: [Method; 5] = [Method::GET, Method::POST, Method::PUT, Method::PATCH, Method::DELETE];
const MAX_ERRORS: usize = 20;

#[derive(Debug, Error)]
#[error("contrat illisible : {0}")]
pub struct Unreadable(String);

impl Unreadable {
    fn new(cause: impl ToString) -> Self {
        Self(cause.to_string())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// L'identité n'est même pas lue.
    Public,
    Optional,
    Required,
}

#[derive(Debug)]
pub struct Operation {
    pub id: String,
    pub method: Method,
    pub path: String,
    pub access: Access,
    /// Schéma du corps, par type de contenu.
    bodies: HashMap<String, Validator>,
    query: Vec<Parameter>,
}

#[derive(Debug)]
struct Parameter {
    name: String,
    is_integer: bool,
    default: Option<Value>,
    schema: Validator,
}

#[derive(Debug)]
pub struct Contract {
    pub version: String,
    pub operations: Vec<Arc<Operation>>,
    ruleset: Validator,
}

/// Document où les `$ref` se résolvent.
struct Document(Value);

impl Document {
    /// Un schéma compilé avec tous les composants du contrat à ses côtés.
    fn compile(&self, schema: &Value) -> Result<Validator, Unreadable> {
        let mut root = schema.as_object().cloned().ok_or_else(|| Unreadable::new("schéma attendu"))?;
        root.insert("components".to_owned(), self.0["components"].clone());
        let options = jsonschema::draft202012::options().should_validate_formats(true);
        options.build(&Value::Object(root)).map_err(Unreadable::new)
    }

    fn resolve<'a>(&'a self, value: &'a Value) -> &'a Value {
        let target = value["$ref"].as_str().and_then(|reference| self.0.pointer(reference.trim_start_matches('#')));
        target.unwrap_or(value)
    }

    fn operation(&self, path: &str, method: Method, operation: &Value) -> Result<Operation, Unreadable> {
        let security = operation.get("security").unwrap_or(&self.0["security"]).as_array().map_or(&[][..], Vec::as_slice);
        let access = if security.is_empty() {
            Access::Public
        } else if security.iter().any(|scheme| scheme.as_object().is_some_and(Map::is_empty)) {
            Access::Optional
        } else {
            Access::Required
        };
        let mut bodies = HashMap::new();
        for (media_type, content) in operation["requestBody"]["content"].as_object().into_iter().flatten() {
            bodies.insert(media_type.clone(), self.compile(&content["schema"])?);
        }
        let mut query = Vec::new();
        for parameter in operation["parameters"].as_array().into_iter().flatten().map(|parameter| self.resolve(parameter)) {
            if parameter["in"] == "query" {
                let schema = self.resolve(&parameter["schema"]);
                query.push(Parameter {
                    name: text(&parameter["name"])?,
                    is_integer: schema["type"] == "integer",
                    default: schema.get("default").cloned(),
                    schema: self.compile(schema)?,
                });
            }
        }
        Ok(Operation { id: text(&operation["operationId"])?, method, path: path.to_owned(), access, bodies, query })
    }
}

fn text(value: &Value) -> Result<String, Unreadable> {
    value.as_str().map(str::to_owned).ok_or_else(|| Unreadable::new("texte attendu"))
}

impl Contract {
    pub fn load() -> Result<Self, Unreadable> {
        let document = Document(serde_json::from_str(DOCUMENT).map_err(Unreadable::new)?);
        let mut operations = Vec::new();
        for (path, item) in document.0["paths"].as_object().into_iter().flatten() {
            for method in METHODS {
                if let Some(operation) = item.get(method.as_str().to_lowercase()) {
                    operations.push(Arc::new(document.operation(path, method, operation)?));
                }
            }
        }
        Ok(Self {
            version: text(&document.0["info"]["version"])?,
            ruleset: document.compile(&document.0["components"]["schemas"]["Ruleset"])?,
            operations,
        })
    }

    /// Contrôle un ruleset composé par l'API, et non reçu tel quel.
    pub fn check_ruleset(&self, ruleset: &Value) -> Result<(), Problem> {
        check(&self.ruleset, ruleset, "/ruleset")
    }
}

impl Operation {
    /// Lit et valide le corps. Les entiers perdent leur `.0` et les UUID leurs majuscules.
    pub fn body(&self, content_type: &str, content: &[u8]) -> Result<Value, Problem> {
        let media_type = content_type.split(';').next().unwrap_or_default().trim().to_lowercase();
        let schema = self.bodies.get(&media_type).ok_or_else(|| Problem::field("", "Type de contenu non pris en charge."))?;
        let mut body = serde_json::from_slice(content).map_err(|_| Problem::field("", "JSON illisible."))?;
        check(schema, &body, "")?;
        normalize(&mut body, false);
        Ok(body)
    }

    /// Paramètres reçus ou par défaut ; ceux que le contrat ignore sont écartés.
    pub fn query(&self, query: &str) -> Result<Map<String, Value>, Problem> {
        let received: HashMap<_, _> = form_urlencoded::parse(query.as_bytes()).collect();
        let mut values = Map::new();
        for parameter in &self.query {
            let value = match received.get(parameter.name.as_str()) {
                Some(text) if parameter.is_integer => {
                    text.parse::<i64>().map_or_else(|_| Value::from(text.as_ref()), Value::from)
                }
                Some(text) => Value::from(text.as_ref()),
                None => match &parameter.default {
                    Some(default) => default.clone(),
                    None => continue,
                },
            };
            check(&parameter.schema, &value, &format!("/{}", parameter.name))?;
            values.insert(parameter.name.clone(), value);
        }
        Ok(values)
    }
}

fn check(schema: &Validator, value: &Value, prefix: &str) -> Result<(), Problem> {
    if let Some(pointer) = nul(value, prefix) {
        return Err(Problem::field(pointer, "Caractère interdit."));
    }
    if schema.is_valid(value) {
        return Ok(());
    }
    let mut causes = Vec::new();
    for error in schema.iter_errors(value).take(MAX_ERRORS) {
        explain(&error, &mut causes);
    }
    // Un champ refusé ailleurs est aussi vu comme « non évalué » : ne garder que la vraie cause.
    if causes.iter().any(|cause| !cause.is_side_effect) {
        causes.retain(|cause| !cause.is_side_effect);
    }
    let mut errors: Vec<FieldError> = Vec::new();
    for cause in causes {
        let pointer = format!("{prefix}{}", cause.pointer);
        if errors.iter().all(|error| error.pointer != pointer) {
            errors.push(FieldError { pointer, detail: cause.detail.into() });
        }
    }
    Err(Problem::invalid(errors))
}

/// PostgreSQL refuse U+0000.
fn nul(value: &Value, pointer: &str) -> Option<String> {
    match value {
        Value::String(text) => text.contains('\0').then(|| pointer.to_owned()),
        Value::Array(items) => items.iter().enumerate().find_map(|(i, item)| nul(item, &format!("{pointer}/{i}"))),
        Value::Object(fields) => fields.iter().find_map(|(name, field)| {
            if name.contains('\0') { Some(pointer.to_owned()) } else { nul(field, &format!("{pointer}/{}", escape(name))) }
        }),
        _ => None,
    }
}

fn escape(name: &str) -> String {
    name.replace('~', "~0").replace('/', "~1")
}

fn normalize(value: &mut Value, is_id: bool) {
    match value {
        Value::String(text) if is_id => text.make_ascii_lowercase(),
        Value::Number(number) => {
            #[expect(clippy::cast_possible_truncation, reason = "valeur entière et bornée, vérifiée juste avant")]
            if let Some(float) = number.as_f64().filter(|_| number.is_f64())
                && float.fract() == 0.0
                && float.abs() < 9e15
            {
                *value = Value::from(float as i64);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| normalize(item, is_id)),
        Value::Object(fields) => {
            for (name, field) in fields {
                normalize(field, name.ends_with("_id") || name.ends_with("_ids") || name == "map_pool");
            }
        }
        _ => {}
    }
}

struct Cause {
    pointer: String,
    detail: &'static str,
    is_side_effect: bool,
}

fn explain(error: &ValidationError<'_>, causes: &mut Vec<Cause>) {
    let pointer = error.instance_path().as_str();
    let mut push = |pointer: String, detail| {
        causes.push(Cause { pointer, detail, is_side_effect: matches!(error.kind(), Kind::UnevaluatedProperties { .. }) });
    };
    match error.kind() {
        Kind::AnyOf { context } | Kind::OneOfNotValid { context } | Kind::OneOfMultipleValid { context } => {
            // La branche utile est celle dont le discriminant correspond.
            let mut branches = context.iter().filter(|branch| !branch.is_empty() && !branch.iter().any(is_constant));
            match (branches.next(), branches.next()) {
                (Some(branch), None) => branch.iter().for_each(|error| explain(error, causes)),
                _ => push(pointer.to_owned(), "Aucune des formes prévues ne correspond."),
            }
        }
        Kind::AdditionalProperties { unexpected } | Kind::UnevaluatedProperties { unexpected } => {
            unexpected.iter().for_each(|name| push(format!("{pointer}/{}", escape(name)), "Champ inconnu."));
        }
        Kind::Required { property } => {
            let of_dependency = error.schema_path().as_str().contains("/dependentRequired");
            let detail =
                if of_dependency { "Champ obligatoire avec les autres réglages choisis." } else { "Champ obligatoire." };
            push(format!("{pointer}/{}", escape(property.as_str().unwrap_or_default())), detail);
        }
        kind => push(pointer.to_owned(), message(kind)),
    }
}

fn is_constant(error: &ValidationError<'_>) -> bool {
    match error.kind() {
        Kind::Constant { .. } => true,
        Kind::AnyOf { context } | Kind::OneOfNotValid { context } => context.iter().flatten().any(is_constant),
        _ => false,
    }
}

const fn message(kind: &Kind) -> &'static str {
    match kind {
        Kind::Type { .. } => "Type incorrect.",
        Kind::Enum { .. } | Kind::Constant { .. } => "Valeur non prévue.",
        Kind::Format { .. } | Kind::Pattern { .. } => "Format incorrect.",
        Kind::MinLength { .. } => "Texte trop court.",
        Kind::MaxLength { .. } => "Texte trop long.",
        Kind::Minimum { .. } => "Valeur trop petite.",
        Kind::Maximum { .. } => "Valeur trop grande.",
        Kind::MinItems { .. } => "Liste trop courte.",
        Kind::MaxItems { .. } => "Liste trop longue.",
        Kind::UniqueItems => "Élément en double.",
        Kind::MinProperties { .. } => "Aucun champ fourni.",
        _ => "Valeur refusée.",
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Contract, Operation, Value};
    use crate::problem::Problem;

    fn operation(contract: &Contract, id: &str) -> usize {
        contract.operations.iter().position(|operation| operation.id == id).unwrap()
    }

    fn pointers(result: Result<Value, Problem>) -> Vec<String> {
        result.unwrap_err().errors().iter().map(|error| format!("{} {}", error.pointer, error.detail)).collect()
    }

    fn post(operation: &Operation, body: &Value) -> Result<Value, Problem> {
        operation.body("application/json; charset=utf-8", body.to_string().as_bytes())
    }

    #[test]
    fn errors_name_each_faulty_field() {
        let contract = Contract::load().unwrap();
        let stage = &contract.operations[operation(&contract, "createStage")];
        let swiss = json!({"name": "A", "type": "swiss", "config": {"inconnu": 1}});
        assert_eq!(pointers(post(stage, &swiss)), ["/config/inconnu Champ inconnu."]);
        assert_eq!(pointers(post(stage, &json!({"type": "ladder"}))), ["/name Champ obligatoire."]);
        assert_eq!(pointers(post(stage, &json!({"name": "A\0", "type": "swiss"}))), ["/name Caractère interdit."]);
        let seeds = &contract.operations[operation(&contract, "setSeeds")];
        assert_eq!(pointers(post(seeds, &json!({"method": "manual"}))), ["/entry_ids Champ obligatoire."]);
        assert_eq!(pointers(seeds.body("text/plain", b"{}")), [" Type de contenu non pris en charge."]);
        assert_eq!(pointers(seeds.body("application/json", b"{")), [" JSON illisible."]);
    }

    #[test]
    fn bodies_are_normalized() {
        let contract = Contract::load().unwrap();
        let entry = &contract.operations[operation(&contract, "createEntry")];
        let id = "01990000-0000-7000-8000-00000000C001";
        let body = post(entry, &json!({"player_id": id})).unwrap();
        assert_eq!(body["player_id"], id.to_lowercase());
        let result = &contract.operations[operation(&contract, "setResult")];
        assert_eq!(result.body("application/json", br#"{"forfeits": [2.0]}"#).unwrap(), json!({"forfeits": [2]}));
    }

    #[test]
    fn query_parameters_have_defaults() {
        let contract = Contract::load().unwrap();
        let list = &contract.operations[operation(&contract, "listTournaments")];
        assert_eq!(Value::Object(list.query("autre=1").unwrap()), json!({"limit": 50}));
        assert_eq!(pointers(list.query("limit=0").map(Value::Object)), ["/limit Valeur trop petite."]);
        assert_eq!(pointers(list.query("state=x&limit=2").map(Value::Object)), ["/state Valeur non prévue."]);
    }
}
