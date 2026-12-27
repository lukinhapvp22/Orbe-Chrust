// Only data crosses this boundary. No file paths, native handles or user profile.
use serde::{Deserialize, Serialize};
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Element {
    pub tag: String,
    pub id: String,
    pub class: String,
    pub text: String,
    pub value: String,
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
    ModuleSource(Option<(String, String)>),
}
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Patch {
    pub index: usize,
    pub text: Option<String>,
    pub class: Option<String>,
    pub color: Option<String>,
    pub background: Option<String>,
    pub hidden: Option<bool>,
}
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Reply {
    pub title: Option<String>,
    pub patches: Vec<Patch>,
    pub errors: usize,
    #[serde(default)]
    pub import: Option<(String, String)>,
}
pub const LIMIT: u64 = 2 * 1024 * 1024;
