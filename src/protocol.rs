// Only data crosses this boundary. No file paths, native handles or user profile.
use serde::{Deserialize, Serialize};
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Element {
    pub tag: String,
    #[serde(default)]
    pub parent: Option<usize>,
    #[serde(default)]
    pub previous: Option<usize>,
    #[serde(default)]
    pub adjacent: bool,
    #[serde(default)]
    pub attributes: Vec<(String, String)>,
    pub id: String,
    pub class: String,
    pub text: String,
    pub value: String,
    #[serde(default)]
    pub checked: Option<bool>,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct PageData {
    pub url: String,
    pub title: String,
    pub elements: Vec<Element>,
    #[serde(default)]
    pub modules: Vec<(Option<String>, String)>,
    pub scripts: Vec<String>,
}
#[derive(Debug, Serialize, Deserialize)]
pub enum Input {
    Start(PageData),
    Click(Vec<usize>),
    ClickWithValues { path: Vec<usize>, values: Vec<(usize, String)>, #[serde(default)] checks: Vec<(usize, bool)>, #[serde(default)] sequence: u64 },
    InputWithValues { path: Vec<usize>, values: Vec<(usize, String)>, #[serde(default)] checks: Vec<(usize, bool)>, #[serde(default)] sequence: u64 },
    ChangeWithValues { path: Vec<usize>, values: Vec<(usize, String)>, #[serde(default)] checks: Vec<(usize, bool)>, #[serde(default)] sequence: u64 },
    TimerTick { values: Vec<(usize, String)>, #[serde(default)] checks: Vec<(usize, bool)>, #[serde(default)] sequence: u64 },
    SubmitWithValues { path: Vec<usize>, values: Vec<(usize, String)>, #[serde(default)] checks: Vec<(usize, bool)>, #[serde(default)] sequence: u64, submitter: Option<usize> },
    ModuleSource(Option<(String, String)>),
}
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Patch {
    pub index: usize,
    pub text: Option<String>,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub checked: Option<bool>,
    #[serde(default)]
    pub attributes: Vec<(String, Option<String>)>,
    pub class: Option<String>,
    pub color: Option<String>,
    pub background: Option<String>,
    pub hidden: Option<bool>,
}
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Reply {
    #[serde(default)]
    pub sequence: u64,
    #[serde(default)]
    pub default_prevented: bool,
    #[serde(default)]
    pub timer_delay_ms: Option<u64>,
    pub title: Option<String>,
    pub patches: Vec<Patch>,
    pub errors: usize,
    #[serde(default)]
    pub submission: Option<Submission>,
    #[serde(default)]
    pub import: Option<(String, String)>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Submission {
    pub form: usize,
    pub submitter: Option<usize>,
    #[serde(default)]
    pub canceled: bool,
}
pub const LIMIT: u64 = 2 * 1024 * 1024;
