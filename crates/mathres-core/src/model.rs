//! Canonical record types. Every struct here maps 1:1 to a JSON file in `.mathres/`.
//!
//! Conventions: only a handful of fields are required, everything else defaults; unknown
//! fields are preserved on rewrite (`extra`) and reported as warnings (except `x_*`).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

macro_rules! str_enum {
    ($(#[$m:meta])* $name:ident default $def:ident { $($var:ident = $s:literal, $label:literal;)+ }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
        pub enum $name { $(#[serde(rename = $s)] $var,)+ }
        impl Default for $name { fn default() -> Self { Self::$def } }
        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$var,)+];
            /// The value used in JSON files.
            pub fn key(self) -> &'static str { match self { $(Self::$var => $s,)+ } }
            /// Human-readable label.
            pub fn label(self) -> &'static str { match self { $(Self::$var => $label,)+ } }
            pub fn parse(s: &str) -> Option<Self> {
                let s = s.trim().to_ascii_lowercase().replace([' ', '-'], "_");
                Self::ALL.iter().copied().find(|v| v.key() == s)
            }
        }
        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(self.key()) }
        }
    };
}

str_enum! { NodeType default Lemma {
    Definition = "definition", "Definition";
    Axiom = "axiom", "Axiom";
    Hypothesis = "hypothesis", "Hypothesis";
    Conjecture = "conjecture", "Conjecture";
    Lemma = "lemma", "Lemma";
    Proposition = "proposition", "Proposition";
    Theorem = "theorem", "Theorem";
    Corollary = "corollary", "Corollary";
    Proof = "proof", "Proof";
    ProofStrategy = "proof_strategy", "Proof strategy";
    Counterexample = "counterexample", "Counterexample";
    Obstruction = "obstruction", "Obstruction";
    ComputationalCertificate = "computational_certificate", "Computational certificate";
    NumericalObservation = "numerical_observation", "Numerical observation";
    OpenQuestion = "open_question", "Open question";
    ExternalResult = "external_result", "External result";
}}

impl NodeType {
    /// Short prefix used for generated identifiers.
    pub fn prefix(self) -> &'static str {
        use NodeType::*;
        match self {
            Definition => "def",
            Axiom => "ax",
            Hypothesis => "hyp",
            Conjecture => "conj",
            Lemma => "lem",
            Proposition => "prop",
            Theorem => "thm",
            Corollary => "cor",
            Proof => "proof",
            ProofStrategy => "strat",
            Counterexample => "cex",
            Obstruction => "obs",
            ComputationalCertificate => "cert",
            NumericalObservation => "num",
            OpenQuestion => "q",
            ExternalResult => "ext",
        }
    }
    pub fn foundational(self) -> bool {
        matches!(self, Self::Definition | Self::Axiom | Self::Hypothesis)
    }
    pub fn computational(self) -> bool {
        matches!(self, Self::ComputationalCertificate | Self::NumericalObservation)
    }
    /// Records that assert something which could be proved.
    pub fn is_claim(self) -> bool {
        use NodeType::*;
        matches!(
            self,
            Conjecture | Lemma | Proposition | Theorem | Corollary | OpenQuestion | ExternalResult
                | Counterexample | Obstruction | ComputationalCertificate
        )
    }
}

str_enum! {
    /// What is mathematically known about the record. Says nothing about formalization.
    MathStatus default Open {
    Open = "open", "Open";
    InProgress = "in_progress", "In progress";
    Partial = "partial", "Partial";
    Conditional = "conditional", "Conditional";
    Proved = "proved", "Proved";
    Disproved = "disproved", "Disproved";
    FailedApproach = "failed_approach", "Failed approach";
    Superseded = "superseded", "Superseded";
    Withdrawn = "withdrawn", "Withdrawn";
}}

str_enum! {
    /// Formal verification status. Always DERIVED from evidence, never stored in a node file.
    FormalStatus default NotAttempted {
    NotAttempted = "not_attempted", "Not attempted";
    Unverified = "unverified", "Unverified";
    Pending = "verification_pending", "Verification pending";
    Verified = "verified", "Verified";
    Failed = "verification_failed", "Verification failed";
    VerifiedWithAssumptions = "verified_with_additional_assumptions", "Verified with additional assumptions";
    Stale = "stale", "Stale";
}}

str_enum! { ReviewStatus default Unreviewed {
    Unreviewed = "unreviewed", "Unreviewed";
    InReview = "in_review", "In review";
    Reviewed = "reviewed", "Reviewed";
    Disputed = "disputed", "Disputed";
}}

str_enum! { WorkflowStatus default Active {
    Backlog = "backlog", "Backlog";
    Active = "active", "Active";
    Blocked = "blocked", "Blocked";
    Done = "done", "Done";
    Archived = "archived", "Archived";
}}

str_enum! {
    /// Read as `from KIND to`.
    EdgeKind default DependsOn {
    DependsOn = "depends_on", "Depends on";
    Proves = "proves", "Proves";
    Implies = "implies", "Implies";
    Requires = "requires", "Requires";
    ReducesTo = "reduces_to", "Reduces to";
    UsesDefinition = "uses_definition", "Uses definition";
    Generalizes = "generalizes", "Generalizes";
    Specializes = "specializes", "Specializes";
    Contradicts = "contradicts", "Contradicts";
    ProvidesCounterexample = "provides_counterexample", "Provides counterexample";
    SupportsComputationally = "supports_computationally", "Supports computationally";
    Supersedes = "supersedes", "Supersedes";
    RelatedTo = "related_to", "Related to";
    Blocks = "blocks", "Blocks";
}}

impl EdgeKind {
    /// Proof-dependency edges take part in cycle detection, support and obligation analysis.
    /// All other kinds are relationships and may form cycles freely.
    pub fn is_logical(self) -> bool {
        matches!(self, Self::DependsOn | Self::Requires | Self::ReducesTo | Self::UsesDefinition | Self::Proves)
    }
}

str_enum! { TaskStatus default Backlog {
    Backlog = "backlog", "Backlog";
    Active = "active", "Active";
    Blocked = "blocked", "Blocked";
    Completed = "completed", "Completed";
    Abandoned = "abandoned", "Abandoned";
}}

str_enum! { Priority default Normal {
    Low = "low", "Low";
    Normal = "normal", "Normal";
    High = "high", "High";
    Critical = "critical", "Critical";
}}

str_enum! {
    /// How much a computation proves.
    Rigor default Heuristic {
    Heuristic = "heuristic", "Heuristic numerical evidence";
    IntervalCertified = "interval_certified", "Interval-certified computation";
    ExactCertified = "exact_certified", "Exact-arithmetic certified computation";
    FormallyVerified = "formally_verified", "Formally verified computation";
}}

str_enum! { JournalKind default Note {
    Note = "note", "Note";
    Decision = "decision", "Decision";
    Interpretation = "interpretation", "Interpretation";
}}

str_enum! {
    /// Human judgement on whether a Lean declaration says what the informal statement says.
    Correspondence default Unreviewed {
    Unreviewed = "unreviewed", "Not reviewed";
    Faithful = "faithful", "Reviewed: faithful";
    Disputed = "disputed", "Reviewed: not faithful";
}}

str_enum! { FailureKind default AttemptFailed {
    AttemptFailed = "attempt_failed", "Unsuccessful attempt";
    Impossibility = "impossibility", "Established impossibility";
}}

str_enum! { StrategyStatus default Open {
    Open = "open", "Open";
    Active = "active", "Active";
    Failed = "failed", "Failed";
    Abandoned = "abandoned", "Abandoned";
    Complete = "complete", "Complete";
}}

fn is_default<T: Default + PartialEq>(t: &T) -> bool {
    *t == T::default()
}

/// A requirement inside a strategy: a record id, or a nested AND / OR group.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Requirement {
    Id(String),
    All { all: Vec<Requirement> },
    Any { any: Vec<Requirement> },
}

impl Requirement {
    pub fn ids(&self, out: &mut Vec<String>) {
        match self {
            Self::Id(s) => out.push(s.clone()),
            Self::All { all: v } | Self::Any { any: v } => v.iter().for_each(|r| r.ids(out)),
        }
    }
    pub fn depth(&self) -> usize {
        match self {
            Self::Id(_) => 1,
            Self::All { all: v } | Self::Any { any: v } => 1 + v.iter().map(|r| r.depth()).max().unwrap_or(0),
        }
    }
}

/// One alternative way to prove the owning record. Strategies are OR-ed together;
/// the entries of `requires` are AND-ed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Strategy {
    pub id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(skip_serializing_if = "is_default")]
    pub status: StrategyStatus,
    pub requires: Vec<Requirement>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum LeanLink {
    Name(String),
    Full(LeanDecl),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LeanDecl {
    /// Fully qualified declaration name.
    pub decl: String,
    /// Source file relative to the project root. Optional; located by scanning if omitted.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub file: String,
    #[serde(default, skip_serializing_if = "is_default")]
    pub correspondence: Correspondence,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

impl LeanLink {
    pub fn decl(&self) -> &str {
        match self {
            Self::Name(n) => n,
            Self::Full(d) => &d.decl,
        }
    }
    pub fn file(&self) -> Option<&str> {
        match self {
            Self::Full(d) if !d.file.is_empty() => Some(&d.file),
            _ => None,
        }
    }
    pub fn correspondence(&self) -> Correspondence {
        match self {
            Self::Name(_) => Correspondence::Unreviewed,
            Self::Full(d) => d.correspondence,
        }
    }
    pub fn to_full(&self) -> LeanDecl {
        match self {
            Self::Name(n) => LeanDecl { decl: n.clone(), ..Default::default() },
            Self::Full(d) => d.clone(),
        }
    }
}

/// Details of a failed approach. Used on `proof_strategy` / `obstruction` records.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Failure {
    /// Record the approach was trying to establish. Its status is unaffected by this failure.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub target: String,
    #[serde(skip_serializing_if = "is_default")]
    pub kind: FailureKind,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub assumptions: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub point_of_failure: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub invalid_inference: String,
    /// Id of a counterexample record.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub counterexample: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub might_work_if: String,
    /// Ids of alternative approaches.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub alternatives: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Node {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: NodeType,
    pub title: String,
    /// Markdown with LaTeX.
    pub statement: String,
    pub hypotheses: Vec<String>,
    pub conclusions: Vec<String>,
    pub math_status: MathStatus,
    pub review_status: ReviewStatus,
    pub workflow_status: WorkflowStatus,
    /// Ids this result's proof needs. ALL are required.
    pub depends_on: Vec<String>,
    /// Alternative proof routes (OR).
    pub strategies: Vec<Strategy>,
    /// Inline Markdown proof. Prefer `.mathres/proofs/<id>.md`, which is linked automatically.
    pub proof: String,
    /// Project-relative path of a Markdown proof stored elsewhere.
    pub proof_file: String,
    pub lean: Vec<LeanLink>,
    /// Project-relative source links, optionally `path:line`.
    pub sources: Vec<String>,
    pub references: Vec<String>,
    /// Slash-separated research area, e.g. `analysis/fourier`.
    pub area: String,
    pub tags: Vec<String>,
    pub tasks: Vec<String>,
    pub failure: Option<Failure>,
    /// Only meaningful for computational records.
    pub rigor: Option<Rigor>,
    pub author: String,
    pub provenance: String,
    pub confidence: String,
    pub review_notes: String,
    pub created: String,
    pub modified: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Edge {
    pub id: String,
    pub from: String,
    pub kind: EdgeKind,
    pub to: String,
    pub note: String,
    pub author: String,
    pub created: String,
    pub modified: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Criterion {
    Text(String),
    Item {
        text: String,
        #[serde(default)]
        done: bool,
    },
}
impl Criterion {
    pub fn text(&self) -> &str {
        match self {
            Self::Text(t) | Self::Item { text: t, .. } => t,
        }
    }
    pub fn done(&self) -> bool {
        matches!(self, Self::Item { done: true, .. })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Progress {
    Text(String),
    Entry {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        at: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        by: String,
        note: String,
    },
}
impl Progress {
    pub fn note(&self) -> &str {
        match self {
            Self::Text(t) | Self::Entry { note: t, .. } => t,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub status: TaskStatus,
    pub priority: Priority,
    pub objective: String,
    pub description: String,
    pub records: Vec<String>,
    pub parent: String,
    pub depends_on: Vec<String>,
    pub acceptance: Vec<Criterion>,
    pub assignee: String,
    pub deliverables: Vec<String>,
    pub progress: Vec<Progress>,
    /// Ids of mathematical records produced by this task.
    pub results: Vec<String>,
    pub area: String,
    pub milestone: String,
    pub packet: String,
    pub strategy: String,
    pub tags: Vec<String>,
    pub created: String,
    pub modified: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Experiment {
    pub id: String,
    pub title: String,
    pub objective: String,
    pub rigor: Rigor,
    pub language: String,
    pub sources: Vec<String>,
    pub parameters: Map<String, Value>,
    pub precision: String,
    pub seeds: Vec<Value>,
    pub outputs: Vec<String>,
    pub environment: Map<String, Value>,
    pub results: String,
    pub limitations: String,
    /// Instructions for a human. MathLedger never executes them.
    pub reproduce: String,
    pub records: Vec<String>,
    pub area: String,
    pub tags: Vec<String>,
    pub author: String,
    pub created: String,
    pub modified: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Reference {
    pub id: String,
    pub title: String,
    pub authors: Vec<String>,
    pub year: Option<i32>,
    pub venue: String,
    pub doi: String,
    pub arxiv: String,
    pub url: String,
    /// Project-relative path to a local copy.
    pub file: String,
    pub bibtex: String,
    pub notes: String,
    pub tags: Vec<String>,
    pub created: String,
    pub modified: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Researcher-authored journal entry. Observed file changes live in `journal/events/*.jsonl`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct JournalEntry {
    pub id: String,
    pub title: String,
    pub kind: JournalKind,
    pub at: String,
    pub author: String,
    pub body: String,
    pub records: Vec<String>,
    pub tags: Vec<String>,
    pub modified: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

str_enum! { Outcome default Failed {
    Verified = "verified", "Verified";
    VerifiedWithAssumptions = "verified_with_additional_assumptions", "Verified with additional assumptions";
    Failed = "verification_failed", "Verification failed";
}}

/// Evidence for exactly one Lean declaration. Written by `mathres verify` / the GUI only.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Evidence {
    pub id: String,
    pub declaration: String,
    /// Records that linked this declaration when it was checked.
    pub records: Vec<String>,
    pub outcome: Outcome,
    pub detail: String,
    /// Elaborated type as printed by Lean.
    pub formal_statement: String,
    pub axioms: Vec<String>,
    pub custom_axioms: Vec<String>,
    pub uses_sorry: bool,
    pub source_file: String,
    pub toolchain: String,
    pub lean_version: String,
    /// path -> sha256 of the source, its local imports, and toolchain/Lake configuration.
    pub fingerprint: BTreeMap<String, String>,
    pub commands: Vec<String>,
    pub output: String,
    pub started: String,
    pub finished: String,
    /// HMAC over the record with a per-machine key kept outside the project.
    pub attestation: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

str_enum! { RecordKind default Node {
    Node = "node", "Mathematical record";
    Edge = "edge", "Edge";
    Task = "task", "Task";
    Experiment = "experiment", "Experiment";
    Reference = "reference", "Reference";
    Journal = "journal", "Journal entry";
    Evidence = "verification", "Verification evidence";
}}

impl RecordKind {
    /// Directory under `.mathres/`.
    pub fn dir(self) -> &'static str {
        match self {
            Self::Node => "nodes",
            Self::Edge => "edges",
            Self::Task => "tasks",
            Self::Experiment => "experiments",
            Self::Reference => "references",
            Self::Journal => "journal",
            Self::Evidence => "verification",
        }
    }
    pub fn required(self) -> &'static [&'static str] {
        match self {
            Self::Node => &["id", "type", "title"],
            Self::Edge => &["id", "from", "kind", "to"],
            Self::Evidence => &["id", "declaration", "outcome"],
            _ => &["id", "title"],
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum Record {
    Node(Node),
    Edge(Edge),
    Task(Task),
    Experiment(Experiment),
    Reference(Reference),
    Journal(JournalEntry),
    Evidence(Evidence),
}

macro_rules! each {
    ($self:expr, $r:ident => $e:expr) => {
        match $self {
            Record::Node($r) => $e,
            Record::Edge($r) => $e,
            Record::Task($r) => $e,
            Record::Experiment($r) => $e,
            Record::Reference($r) => $e,
            Record::Journal($r) => $e,
            Record::Evidence($r) => $e,
        }
    };
}

impl Record {
    pub fn kind(&self) -> RecordKind {
        match self {
            Self::Node(_) => RecordKind::Node,
            Self::Edge(_) => RecordKind::Edge,
            Self::Task(_) => RecordKind::Task,
            Self::Experiment(_) => RecordKind::Experiment,
            Self::Reference(_) => RecordKind::Reference,
            Self::Journal(_) => RecordKind::Journal,
            Self::Evidence(_) => RecordKind::Evidence,
        }
    }
    pub fn id(&self) -> &str {
        each!(self, r => &r.id)
    }
    pub fn extra(&self) -> &Map<String, Value> {
        each!(self, r => &r.extra)
    }
    pub fn title(&self) -> String {
        match self {
            Self::Node(r) => r.title.clone(),
            Self::Task(r) => r.title.clone(),
            Self::Experiment(r) => r.title.clone(),
            Self::Reference(r) => r.title.clone(),
            Self::Journal(r) => r.title.clone(),
            Self::Evidence(r) => r.declaration.clone(),
            Self::Edge(r) => format!("{} {} {}", r.from, r.kind.label().to_lowercase(), r.to),
        }
    }
    pub fn set_modified(&mut self, at: &str) {
        match self {
            Self::Node(r) => r.modified = at.into(),
            Self::Edge(r) => r.modified = at.into(),
            Self::Task(r) => r.modified = at.into(),
            Self::Experiment(r) => r.modified = at.into(),
            Self::Reference(r) => r.modified = at.into(),
            Self::Journal(r) => r.modified = at.into(),
            Self::Evidence(_) => {}
        }
    }
    pub fn modified(&self) -> &str {
        match self {
            Self::Node(r) => &r.modified,
            Self::Edge(r) => &r.modified,
            Self::Task(r) => &r.modified,
            Self::Experiment(r) => &r.modified,
            Self::Reference(r) => &r.modified,
            Self::Journal(r) if r.modified.is_empty() => &r.at,
            Self::Journal(r) => &r.modified,
            Self::Evidence(r) => &r.finished,
        }
    }
    pub fn area(&self) -> &str {
        match self {
            Self::Node(r) => &r.area,
            Self::Task(r) => &r.area,
            Self::Experiment(r) => &r.area,
            _ => "",
        }
    }
    pub fn tags(&self) -> &[String] {
        match self {
            Self::Node(r) => &r.tags,
            Self::Task(r) => &r.tags,
            Self::Experiment(r) => &r.tags,
            Self::Reference(r) => &r.tags,
            Self::Journal(r) => &r.tags,
            _ => &[],
        }
    }
    pub fn author(&self) -> &str {
        match self {
            Self::Node(r) => &r.author,
            Self::Edge(r) => &r.author,
            Self::Task(r) => &r.assignee,
            Self::Experiment(r) => &r.author,
            Self::Journal(r) => &r.author,
            _ => "",
        }
    }
    pub fn as_node(&self) -> Option<&Node> {
        if let Self::Node(n) = self { Some(n) } else { None }
    }
    pub fn as_task(&self) -> Option<&Task> {
        if let Self::Task(n) = self { Some(n) } else { None }
    }
    pub fn as_edge(&self) -> Option<&Edge> {
        if let Self::Edge(n) = self { Some(n) } else { None }
    }

    /// Parse a record, reporting missing required fields in plain language.
    pub fn parse(kind: RecordKind, text: &str) -> Result<Record, String> {
        let v: Value =
            serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| format!("invalid JSON: {e}"))?;
        Self::from_value(kind, v)
    }

    pub fn from_value(kind: RecordKind, v: Value) -> Result<Record, String> {
        let obj = v.as_object().ok_or("expected a JSON object")?;
        for f in kind.required() {
            match obj.get(*f) {
                None | Some(Value::Null) => return Err(format!("missing required field `{f}`")),
                Some(Value::String(s)) if s.trim().is_empty() => return Err(format!("required field `{f}` is empty")),
                _ => {}
            }
        }
        let e = |e: serde_json::Error| e.to_string();
        let rec = match kind {
            RecordKind::Node => Record::Node(serde_json::from_value(v).map_err(e)?),
            RecordKind::Edge => Record::Edge(serde_json::from_value(v).map_err(e)?),
            RecordKind::Task => Record::Task(serde_json::from_value(v).map_err(e)?),
            RecordKind::Experiment => Record::Experiment(serde_json::from_value(v).map_err(e)?),
            RecordKind::Reference => Record::Reference(serde_json::from_value(v).map_err(e)?),
            RecordKind::Journal => Record::Journal(serde_json::from_value(v).map_err(e)?),
            RecordKind::Evidence => Record::Evidence(serde_json::from_value(v).map_err(e)?),
        };
        crate::ids::check(rec.id())?;
        if let Record::Node(n) = &rec {
            if n.strategies.iter().flat_map(|s| &s.requires).any(|r| r.depth() > 16) {
                return Err("strategy requirement groups are nested more than 16 levels deep".into());
            }
        }
        Ok(rec)
    }

    /// Compact value: empty known fields are omitted, unknown fields kept verbatim.
    pub fn to_value(&self) -> Value {
        let mut v = each!(self, r => serde_json::to_value(r)).expect("records always serialize");
        let (extra, req) = (self.extra(), self.kind().required());
        if let Some(o) = v.as_object_mut() {
            o.retain(|k, v| {
                extra.contains_key(k)
                    || req.contains(&k.as_str())
                    || match v {
                        Value::Null => false,
                        Value::String(s) => !s.is_empty(),
                        Value::Array(a) => !a.is_empty(),
                        Value::Object(a) => !a.is_empty(),
                        _ => true,
                    }
            });
        }
        v
    }
    pub fn to_json(&self) -> String {
        let mut s = serde_json::to_string_pretty(&self.to_value()).expect("records always serialize");
        s.push('\n');
        s
    }

    /// Every id this record mentions, with the role of the mention. Drives backlinks.
    pub fn refs(&self) -> Vec<(String, RefRole)> {
        use RefRole::*;
        use std::slice::from_ref;
        let mut out: Vec<(String, RefRole)> = vec![];
        let mut many = |ids: &[String], role: RefRole| out.extend(ids.iter().map(|i| (i.clone(), role)));
        let mut texts: Vec<&str> = vec![];
        match self {
            Self::Node(n) => {
                many(&n.depends_on, Dependency);
                many(&n.references, Citation);
                many(&n.tasks, TaskLink);
                many(&crate::counterexample::get(n).targets, CounterexampleTarget);
                let mut ids = vec![];
                n.strategies.iter().flat_map(|s| &s.requires).for_each(|r| r.ids(&mut ids));
                many(&ids, StrategyRequirement);
                if let Some(f) = &n.failure {
                    many(from_ref(&f.target), FailureTarget);
                    many(from_ref(&f.counterexample), Counterexample);
                    many(&f.alternatives, Alternative);
                    texts.extend([f.point_of_failure.as_str(), &f.invalid_inference, &f.might_work_if]);
                }
                texts.extend([n.statement.as_str(), &n.proof, &n.review_notes]);
                texts.extend(n.hypotheses.iter().chain(&n.conclusions).map(|s| s.as_str()));
            }
            Self::Edge(e) => {
                many(from_ref(&e.from), EdgeFrom);
                many(from_ref(&e.to), EdgeTo);
            }
            Self::Task(t) => {
                many(&t.records, TaskRecord);
                many(&t.results, TaskResult);
                many(&t.depends_on, TaskDependency);
                many(from_ref(&t.parent), TaskParent);
                texts.extend([t.objective.as_str(), &t.description]);
            }
            Self::Experiment(x) => {
                many(&x.records, ExperimentRecord);
                texts.extend([x.results.as_str(), &x.objective, &x.limitations]);
            }
            Self::Reference(r) => texts.push(&r.notes),
            Self::Journal(j) => {
                many(&j.records, JournalRecord);
                texts.push(&j.body);
            }
            Self::Evidence(v) => many(&v.records, EvidenceRecord),
        }
        for t in texts {
            out.extend(wiki_links(t).into_iter().map(|l| (l, Mention)));
        }
        out.retain(|(i, _)| !i.is_empty());
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RefRole {
    Dependency,
    StrategyRequirement,
    EdgeFrom,
    EdgeTo,
    Citation,
    TaskLink,
    FailureTarget,
    CounterexampleTarget,
    Counterexample,
    Alternative,
    TaskRecord,
    TaskResult,
    TaskDependency,
    TaskParent,
    ExperimentRecord,
    JournalRecord,
    EvidenceRecord,
    Mention,
}
impl RefRole {
    /// What the referencing record is, relative to the referenced one.
    pub fn label(self) -> &'static str {
        use RefRole::*;
        match self {
            Dependency => "depends on this",
            StrategyRequirement => "strategy requires this",
            EdgeFrom => "edge from this",
            EdgeTo => "edge to this",
            Citation => "cites this",
            TaskLink => "links this task",
            FailureTarget => "failed attempt at this",
            CounterexampleTarget => "candidate counterexample to this",
            Counterexample => "uses this counterexample",
            Alternative => "lists this as alternative",
            TaskRecord => "task about this",
            TaskResult => "task that produced this",
            TaskDependency => "task waiting on this",
            TaskParent => "subtask of this",
            ExperimentRecord => "experiment about this",
            JournalRecord => "journal entry about this",
            EvidenceRecord => "verification evidence",
            Mention => "mentions this",
        }
    }
}

/// Extract `[[id]]` / `[[id|label]]` references.
pub fn wiki_links(text: &str) -> Vec<String> {
    let mut out = vec![];
    let mut rest = text;
    while let Some(i) = rest.find("[[") {
        rest = &rest[i + 2..];
        let Some(j) = rest.find("]]") else { break };
        let id = rest[..j].split('|').next().unwrap_or("").trim();
        if crate::ids::check(id).is_ok() {
            out.push(id.to_string());
        }
        rest = &rest[j + 2..];
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    Green,
    Yellow,
    Red,
    Blue,
    Purple,
    Gray,
}

impl MathStatus {
    pub fn tone(self) -> Tone {
        match self {
            Self::Proved => Tone::Green,
            Self::Disproved | Self::FailedApproach => Tone::Red,
            Self::Superseded | Self::Withdrawn => Tone::Gray,
            _ => Tone::Yellow,
        }
    }
}
impl FormalStatus {
    pub fn tone(self) -> Tone {
        match self {
            Self::Verified => Tone::Green,
            Self::Failed => Tone::Red,
            Self::VerifiedWithAssumptions | Self::Pending => Tone::Yellow,
            _ => Tone::Gray,
        }
    }
}
impl ReviewStatus {
    pub fn tone(self) -> Tone {
        match self {
            Self::Unreviewed => Tone::Gray,
            Self::InReview => Tone::Yellow,
            Self::Reviewed => Tone::Green,
            Self::Disputed => Tone::Red,
        }
    }
}
impl Node {
    /// Display tone. `unconditional` is the derived support value: a result marked "proved" whose
    /// prerequisites are not all established must not look like an unconditional proof.
    pub fn tone(&self, unconditional: bool) -> Tone {
        if matches!(self.math_status, MathStatus::Disproved | MathStatus::FailedApproach) {
            return Tone::Red;
        }
        if matches!(self.math_status, MathStatus::Superseded | MathStatus::Withdrawn)
            || self.workflow_status == WorkflowStatus::Archived
        {
            return Tone::Gray;
        }
        if self.kind.foundational() {
            return Tone::Blue;
        }
        if self.kind.computational() {
            return Tone::Purple;
        }
        if self.math_status == MathStatus::Proved && !unconditional {
            return Tone::Yellow;
        }
        self.math_status.tone()
    }
}

// ---------------------------------------------------------------------------------------------
// Manifest

pub const SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Objective {
    pub title: String,
    /// Record this objective is about, if any.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub record: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct LeanConfig {
    /// Directory holding `lean-toolchain` and the lakefile, relative to the project root.
    pub workspace: String,
    /// Lake `srcDir` relative to the workspace, if not the workspace itself.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub src_dir: String,
    /// Extra directories containing compiled Lean imports, relative to the project root.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub import_dirs: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Preferences {
    /// Seconds of inactivity before an edited document is saved; 0 disables autosave.
    pub autosave_seconds: u32,
    /// Append observed record changes to `journal/events/`.
    pub record_events: bool,
    pub default_tab: String,
    pub default_graph_view: String,
    /// Dashboard section keys to hide.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub dashboard_hidden: Vec<String>,
    /// When large files are read by streaming instead of being loaded whole.
    pub large_files: crate::big_file::StreamMode,
    /// Size in MiB above which automatic mode streams a file.
    pub large_file_mb: u32,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            autosave_seconds: 3,
            record_events: true,
            default_tab: "dashboard".into(),
            default_graph_view: "main".into(),
            dashboard_hidden: vec![],
            large_files: Default::default(),
            large_file_mb: 8,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Manifest {
    pub schema_version: u32,
    pub project_id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub objectives: Vec<Objective>,
    /// Directories scanned for source files, relative to the project root.
    #[serde(default)]
    pub source_dirs: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lean: Option<LeanConfig>,
    #[serde(default)]
    pub preferences: Preferences,
    /// Files marked as documents or diagrams, listed first in the Documents and Diagrams views.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub documents: Vec<DocumentEntry>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// A file marked as a project document. The file itself is never copied or changed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct DocumentEntry {
    /// Project-relative path.
    pub path: String,
    /// Shown instead of the file's first heading.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// `document` (the default) or `diagram`.
    #[serde(skip_serializing_if = "DocKind::is_document")]
    pub kind: DocKind,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DocKind {
    #[default]
    Document,
    Diagram,
}
impl DocKind {
    pub fn is_document(&self) -> bool {
        *self == DocKind::Document
    }
}
