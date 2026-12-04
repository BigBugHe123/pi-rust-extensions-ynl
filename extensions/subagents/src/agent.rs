use std::path::PathBuf;

use serde::Serialize;

use crate::frontmatter::{FmValue, Frontmatter};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Builtin,
    Global,
    Project,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::Builtin => "built-in",
            Source::Global => "global",
            Source::Project => "project",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PromptMode {
    #[default]
    Append,
    Replace,
}

/// The `exposure` frontmatter key: how pi offers the agent as a context entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Exposure {
    Direct,
    Deferred,
}

impl Exposure {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "direct" => Some(Self::Direct),
            "deferred" => Some(Self::Deferred),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::Deferred => "deferred",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentDef {
    pub name: String,
    pub description: String,
    pub prompt: String,
    /// `None` gives the child every tool except `subagent`.
    pub tools: Option<Vec<String>>,
    /// Removed from the child's tools (Claude `disallowedTools`).
    pub disallowed_tools: Vec<String>,
    /// `provider/id`; `None` inherits the parent session's model and thinking level.
    pub model: Option<String>,
    pub thinking: Option<String>,
    pub max_turns: Option<u32>,
    pub prompt_mode: PromptMode,
    /// `None` leaves the choice to pi's `contextExposure` setting.
    pub exposure: Option<Exposure>,
    #[serde(skip)]
    pub runtime: RuntimeOptions,
    pub source: Source,
    pub builtin: bool,
    /// Override files that changed this agent, lowest precedence first.
    pub files: Vec<PathBuf>,
}

impl AgentDef {
    pub fn overridden(&self) -> bool {
        self.builtin && !self.files.is_empty()
    }

    pub fn tools_label(&self) -> String {
        match &self.tools {
            Some(tools) if tools.is_empty() => "none".into(),
            Some(tools) => tools.join(", "),
            None => "all".into(),
        }
    }

    pub fn model_label(&self) -> String {
        let model = self.model.as_deref().unwrap_or("session model");
        match &self.thinking {
            Some(thinking) => format!("{model}, thinking {thinking}"),
            None if self.model.is_none() => format!("{model} and thinking"),
            None => model.to_owned(),
        }
    }
}

/// The fields of one agent file. `None` keeps the value from lower layers.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AgentPatch {
    pub name: Option<String>,
    pub description: Option<String>,
    pub prompt: Option<String>,
    pub tools: Option<Option<Vec<String>>>,
    pub disallowed_tools: Option<Vec<String>>,
    pub model: Option<Option<String>>,
    pub thinking: Option<Option<String>>,
    pub max_turns: Option<u32>,
    pub prompt_mode: Option<PromptMode>,
    pub exposure: Option<Exposure>,
    pub runtime: RuntimeOptions,
    /// An `exposure` value that is not `direct` or `deferred`.
    pub bad_exposure: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuntimeOptions {
    pub enabled: Option<bool>,
    pub load_skills: Option<bool>,
    pub skill_paths: Option<Vec<String>>,
    pub load_extensions: Option<bool>,
    pub extension_paths: Option<Vec<String>>,
    pub mcp: Option<bool>,
    pub codemode: Option<String>,
    pub inherit_context: Option<bool>,
    pub background: Option<bool>,
}

impl RuntimeOptions {
    fn read(fm: &Frontmatter) -> Self {
        let switch = |key| match fm.text(key)?.to_ascii_lowercase().as_str() {
            "true" | "on" | "all" => Some(true),
            "false" | "off" | "none" => Some(false),
            _ => None,
        };
        let paths = |path_key, names_key| {
            fm.get(path_key).map(|value| value.as_list()).or_else(|| {
                fm.get(names_key)
                    .filter(|value| {
                        !value.as_list().iter().any(|name| {
                            matches!(
                                name.as_str(),
                                "*" | "all" | "on" | "true" | "off" | "false" | "none"
                            )
                        })
                    })
                    .map(|_| Vec::new())
            })
        };
        Self {
            enabled: switch("enabled"),
            load_skills: switch("loadSkills").or_else(|| switch("skills")),
            skill_paths: paths("skillPaths", "skills"),
            load_extensions: switch("loadExtensions").or_else(|| switch("extensions")),
            extension_paths: paths("extensionPaths", "extensions"),
            mcp: switch("mcp"),
            codemode: fm.text("codemode").map(|value| match value.as_str() {
                "true" => "on".to_owned(),
                "false" => "off".to_owned(),
                _ => value,
            }),
            inherit_context: switch("inheritContext"),
            background: switch("runInBackground"),
        }
    }

    fn apply(self, target: &mut Self) {
        target.enabled = self.enabled.or(target.enabled);
        target.load_skills = self.load_skills.or(target.load_skills);
        target.skill_paths = self.skill_paths.or(target.skill_paths.take());
        target.load_extensions = self.load_extensions.or(target.load_extensions);
        target.extension_paths = self.extension_paths.or(target.extension_paths.take());
        target.mcp = self.mcp.or(target.mcp);
        target.codemode = self.codemode.or(target.codemode.take());
        target.inherit_context = self.inherit_context.or(target.inherit_context);
        target.background = self.background.or(target.background);
    }
}

impl AgentPatch {
    pub fn from_frontmatter(fm: &Frontmatter) -> Self {
        let tools = fm.get("tools").map(|value| {
            let names = value.as_list();
            let all = names.iter().any(|name| name == "*" || name == "all");
            (!all).then(|| map_tools(&names))
        });
        let exposure = fm.text("exposure");
        let exposure = exposure.as_deref();
        Self {
            name: fm.text("name"),
            description: fm.text("description"),
            prompt: Some(fm.body.clone()).filter(|body| !body.is_empty()),
            tools,
            disallowed_tools: fm
                .get("disallowedTools")
                .map(|value| map_tools(&value.as_list())),
            model: fm.get("model").map(|value| model_value(&value.as_text())),
            thinking: fm.get("thinking").map(|value| {
                let level = value.as_text().trim().to_ascii_lowercase();
                Some(level).filter(|level| !level.is_empty() && level != "inherit")
            }),
            max_turns: fm
                .text("maxTurns")
                .and_then(|turns| turns.trim().parse().ok()),
            prompt_mode: fm
                .text("systemPromptMode")
                .or_else(|| fm.text("promptMode"))
                .map(|mode| {
                    if mode.trim().eq_ignore_ascii_case("replace") {
                        PromptMode::Replace
                    } else {
                        PromptMode::Append
                    }
                }),
            exposure: exposure.and_then(Exposure::parse),
            runtime: RuntimeOptions::read(fm),
            bad_exposure: exposure
                .filter(|raw| Exposure::parse(raw).is_none())
                .map(str::to_owned),
        }
    }

    pub fn apply(self, agent: &mut AgentDef) {
        if let Some(description) = self.description {
            agent.description = description;
        }
        if let Some(prompt) = self.prompt {
            agent.prompt = prompt;
        }
        if let Some(tools) = self.tools {
            agent.tools = tools;
        }
        if let Some(disallowed) = self.disallowed_tools {
            agent.disallowed_tools = disallowed;
        }
        if let Some(model) = self.model {
            agent.model = model;
        }
        if let Some(thinking) = self.thinking {
            agent.thinking = thinking;
        }
        if let Some(turns) = self.max_turns {
            agent.max_turns = Some(turns).filter(|turns| *turns > 0);
        }
        if let Some(mode) = self.prompt_mode {
            agent.prompt_mode = mode;
        }
        self.runtime.apply(&mut agent.runtime);
        if let Some(exposure) = self.exposure {
            agent.exposure = Some(exposure);
        }
    }
}

/// `inherit` and the Claude aliases `sonnet`, `opus`, `haiku` use the session model.
pub fn model_value(raw: &str) -> Option<String> {
    let model = raw.trim();
    let alias = ["", "inherit", "default", "sonnet", "opus", "haiku"];
    if alias.iter().any(|a| model.eq_ignore_ascii_case(a)) {
        None
    } else {
        Some(model.to_owned())
    }
}

/// Maps Claude Code tool names to pi tool names; other names pass through lowercased.
pub fn map_tools(names: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in names {
        let base = name.split('(').next().unwrap_or(name).trim();
        let mapped: String = match base {
            "Read" => "read".into(),
            "Write" => "write".into(),
            "Edit" | "MultiEdit" | "NotebookEdit" => "edit".into(),
            "Bash" | "BashOutput" => "bash".into(),
            "Grep" => "grep".into(),
            "Glob" => "find".into(),
            "LS" => "ls".into(),
            "TodoWrite" | "TodoRead" => "todo".into(),
            "Task" | "Agent" | "KillBash" | "KillShell" | "none" => continue,
            other if other.starts_with("mcp__") => other.into(),
            other => other.to_ascii_lowercase(),
        };
        if !mapped.is_empty() && !out.contains(&mapped) {
            out.push(mapped);
        }
    }
    out
}

/// The file text for an agent made from scratch in `/agents`.
pub fn new_agent_file(name: &str, description: &str, prompt: &str) -> Frontmatter {
    Frontmatter {
        fields: vec![
            ("name".into(), FmValue::Text(name.into())),
            ("description".into(), FmValue::Text(description.into())),
            ("tools".into(), FmValue::Text("read, grep, find, ls".into())),
            ("model".into(), FmValue::Text("inherit".into())),
        ],
        body: prompt.to_owned(),
    }
}
