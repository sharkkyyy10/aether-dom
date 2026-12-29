//! The intent graph: what a page contains and what it lets you do.

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// What a region of a page is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Search,
    AddToCart,
    Login,
    Signup,
    FormGeneric,
    Filter,
    Action,
    Paginate,
    Navigate,
    Status,
    Content,
    Table,
    List,
    Media,
    Links,
}

impl Kind {
    /// All kinds, most useful to an agent first.
    pub const ALL: [Self; 15] = [
        Self::Search,
        Self::AddToCart,
        Self::Login,
        Self::Signup,
        Self::FormGeneric,
        Self::Filter,
        Self::Action,
        Self::Paginate,
        Self::Navigate,
        Self::Status,
        Self::Content,
        Self::Table,
        Self::List,
        Self::Media,
        Self::Links,
    ];

    /// The name used in JSON.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Search => "search",
            Self::AddToCart => "add_to_cart",
            Self::Login => "login",
            Self::Signup => "signup",
            Self::FormGeneric => "form_generic",
            Self::Filter => "filter",
            Self::Action => "action",
            Self::Paginate => "paginate",
            Self::Navigate => "navigate",
            Self::Status => "status",
            Self::Content => "content",
            Self::Table => "table",
            Self::List => "list",
            Self::Media => "media",
            Self::Links => "links",
        }
    }

    /// True for regions a visitor acts on, as opposed to regions a visitor reads.
    #[must_use]
    pub const fn is_actionable(self) -> bool {
        (self as u8) <= (Self::Navigate as u8)
    }
}

/// What calling a function does to the world.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    /// Changes nothing.
    Read,
    /// Changes something, but calling it twice is the same as calling it once.
    Idempotent,
    /// Changes something every time it is called.
    Mutating,
    /// Spends money.
    Payment,
}

/// Parameter types.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParamType {
    String,
    Number,
    Bool,
    Enum,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// Writes whole numbers without a fraction: `12`, not `12.0`.
#[allow(clippy::cast_possible_truncation, clippy::ref_option)] // Guarded by the range check; signature set by serde.
pub(crate) fn plain_number<S: serde::Serializer>(v: &Option<f64>, s: S) -> Result<S::Ok, S::Error> {
    match v {
        Some(n) if n.fract() == 0.0 && n.abs() < 9e15 => s.serialize_i64(*n as i64),
        Some(n) => s.serialize_f64(*n),
        None => s.serialize_none(),
    }
}

/// One typed parameter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Param {
    #[serde(rename = "type")]
    pub ty: ParamType,
    #[serde(default, skip_serializing_if = "is_false")]
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "plain_number"
    )]
    pub min: Option<f64>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "plain_number"
    )]
    pub max: Option<f64>,
    /// Accepted values of an `enum`.
    #[serde(default, rename = "values", skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// What the page shows for each value, when that says more than the value does.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    /// True when several values can be chosen.
    #[serde(default, skip_serializing_if = "is_false")]
    pub multiple: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    /// The parameter names an item of this node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub of: Option<String>,
    /// The label a person sees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

impl Param {
    /// An optional parameter with nothing else known about it.
    #[must_use]
    pub const fn new(ty: ParamType) -> Self {
        Self {
            ty,
            required: false,
            format: None,
            min: None,
            max: None,
            options: Vec::new(),
            labels: Vec::new(),
            multiple: false,
            default: None,
            of: None,
            label: None,
        }
    }
}

/// How a step acts on its target.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    /// Type the parameter into the target.
    Fill,
    /// Choose the option whose value is the parameter.
    Select,
    /// Tick or untick the target.
    Check,
    /// Tick the radio buttons or checkboxes called `name` whose values are the parameter.
    Choose,
    /// Submit the target form.
    Submit,
    /// Press the target.
    Click,
    /// Press the link or button inside the target whose text is the parameter.
    ClickText,
    /// Inside the target, find the direct child whose title is the parameter and press `inner` in it.
    ClickInItem,
    /// Press the Enter key in the target.
    PressEnter,
}

/// One step of a function. Targets are `css:` selectors that match exactly one element.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub op: Op,
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub param: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inner: Option<String>,
}

impl Step {
    #[must_use]
    pub fn new(op: Op, selector: &str) -> Self {
        Self {
            op,
            target: format!("css:{selector}"),
            param: None,
            name: None,
            inner: None,
        }
    }

    #[must_use]
    pub fn with_param(mut self, param: &str) -> Self {
        self.param = Some(param.to_owned());
        self
    }

    /// The selector without its `css:` prefix.
    #[must_use]
    pub fn selector(&self) -> &str {
        self.target.strip_prefix("css:").unwrap_or(&self.target)
    }
}

/// A callable function compiled from a page region.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Function {
    #[serde(rename = "fn")]
    pub name: String,
    /// The node this function came from.
    pub node: String,
    pub effect: Effect,
    pub params: IndexMap<String, Param>,
    #[serde(rename = "do")]
    pub steps: Vec<Step>,
}

/// One region of the page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Intent {
    pub id: String,
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Selector of the element, without prefix.
    pub at: String,
    /// Names of the functions this region offers.
    #[serde(default, rename = "fn", skip_serializing_if = "Vec::is_empty")]
    pub functions: Vec<String>,
    /// Facts about the region as a whole, most useful first.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub info: Map<String, Value>,
    /// Rows, links, list entries or text blocks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<Value>,
}

/// Everything the engine knows about a page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IntentGraph {
    /// Engine version that wrote the graph.
    pub aether: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub lang: String,
    pub functions: Vec<Function>,
    pub intents: Vec<Intent>,
}
