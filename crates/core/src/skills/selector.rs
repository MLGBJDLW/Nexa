use std::collections::{BTreeMap, BTreeSet, HashSet};

use crate::db::Database;
use crate::error::CoreError;
use strsim::jaro_winkler;

use super::model::Skill;

const MAX_AVAILABLE_SKILL_METADATA: usize = 12;
const FUZZY_THRESHOLD: f32 = 0.82;

/// Tokenize a text into lowercase alphanumeric word tokens (length ≥ 2).
pub(crate) fn tokenize(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 2)
        .map(|w| w.to_string())
        .collect()
}

pub(crate) fn normalize_text(text: &str) -> String {
    text.to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn token_aliases(token: &str) -> &'static [&'static str] {
    match token {
        _ if [
            "操作桌面",
            "操控桌面",
            "点击窗口",
            "操作窗口",
            "点击控件",
            "操控浏览器",
            "操作浏览器",
        ]
        .iter()
        .any(|phrase| token.contains(phrase)) =>
        {
            &["computer", "window", "controls"]
        }
        "debug" | "diagnose" | "diagnostics" | "troubleshoot" | "failure" | "error" | "broken"
        | "regression" => &[
            "diagnose",
            "debug",
            "troubleshoot",
            "failure",
            "error",
            "regression",
        ],
        "agent" | "agents" | "claude" | "deepseek" | "eval" | "evaluation" | "benchmark"
        | "accuracy" | "hitrate" | "hit" | "routing" | "router" => &[
            "agent",
            "routing",
            "router",
            "tool",
            "tools",
            "evaluation",
            "benchmark",
            "quality",
            "diagnose",
        ],
        "frontend" | "ui" | "ux" | "interface" | "layout" | "style" | "styles" | "css"
        | "visual" | "color" | "colour" | "button" | "theme" => &[
            "frontend",
            "ui",
            "ux",
            "interface",
            "layout",
            "style",
            "visual",
            "design",
            "color",
        ],
        "refactor" | "refactoring" | "architecture" | "architectural" | "cleanup"
        | "maintainability" => &[
            "refactor",
            "refactoring",
            "architecture",
            "cleanup",
            "maintainability",
            "code",
        ],
        "tdd" | "test" | "tests" | "testing" | "coverage" => {
            &["tdd", "test", "tests", "testing", "coverage"]
        }
        "diagram" | "diagramming" | "draw" | "flow" | "flowchart" | "visualize" | "visualise"
        | "mermaid" | "workflow" => &["diagram", "flowchart", "visual", "workflow", "mermaid"],
        "slide" | "slides" | "deck" | "presentation" | "ppt" | "pptx" => {
            &["slides", "deck", "presentation", "pptx"]
        }
        "report" | "doc" | "docx" | "document" => &["report", "document", "docx"],
        "sheet" | "sheets" | "spreadsheet" | "workbook" | "xlsx" | "excel" => {
            &["spreadsheet", "workbook", "xlsx", "excel"]
        }
        "cite" | "citation" | "citations" | "source" | "sources" | "evidence" => {
            &["cite", "citation", "source", "evidence"]
        }
        _ if token.contains("诊断")
            || token.contains("排查")
            || token.contains("调试")
            || token.contains("报错")
            || token.contains("失败")
            || token.contains("不工作")
            || token.contains("回归") =>
        {
            &[
                "diagnose",
                "debug",
                "troubleshoot",
                "failure",
                "error",
                "regression",
            ]
        }
        _ if token.contains("命中")
            || token.contains("准确率")
            || token.contains("召回率")
            || token.contains("评测")
            || token.contains("基准")
            || token.contains("路由")
            || token.contains("工具选择")
            || token.contains("claude")
            || token.contains("deepseek")
            || token.contains("智能体") =>
        {
            &[
                "agent",
                "routing",
                "router",
                "tool",
                "tools",
                "evaluation",
                "benchmark",
                "quality",
                "diagnose",
            ]
        }
        _ if token.contains("界面")
            || token.contains("前端")
            || token.contains("样式")
            || token.contains("视觉")
            || token.contains("布局")
            || token.contains("颜色")
            || token.contains("按钮")
            || token.contains("主题")
            || token.contains("颜表情") =>
        {
            &[
                "frontend",
                "ui",
                "ux",
                "interface",
                "layout",
                "style",
                "visual",
                "design",
                "color",
            ]
        }
        _ if token.contains("重构")
            || token.contains("架构")
            || token.contains("代码细节")
            || token.contains("清理")
            || token.contains("维护性") =>
        {
            &[
                "refactor",
                "refactoring",
                "architecture",
                "cleanup",
                "maintainability",
                "code",
            ]
        }
        _ if token.contains("测试")
            || token.contains("覆盖率")
            || token.contains("测试驱动")
            || token.contains("先写测试") =>
        {
            &["tdd", "test", "tests", "testing", "coverage"]
        }
        _ if token.contains("ppt")
            || token.contains("幻灯片")
            || token.contains("演示文稿")
            || token.contains("演示")
            || token.contains("简报")
            || token.contains("母版")
            || token.contains("讲者备注")
            || token.contains("演讲者备注") =>
        {
            &["slides", "deck", "presentation", "pptx"]
        }
        _ if token.contains("xlsx")
            || token.contains("excel")
            || token.contains("电子表格")
            || token.contains("工作簿")
            || token.contains("工作表")
            || token.contains("单元格")
            || token.contains("数据透视")
            || token.contains("公式") =>
        {
            &["spreadsheet", "workbook", "xlsx", "excel"]
        }
        _ if token.contains("docx")
            || token.contains("word")
            || token.contains("文档")
            || token.contains("合同")
            || token.contains("备忘录")
            || token.contains("批注")
            || token.contains("修订") =>
        {
            &["report", "document", "docx"]
        }
        _ if token.contains("小说")
            || token.contains("网文")
            || token.contains("故事")
            || token.contains("章节")
            || token.contains("角色")
            || token.contains("剧情")
            || token.contains("伏笔") =>
        {
            &[
                "fiction",
                "novel",
                "story",
                "chapter",
                "character",
                "plot",
                "chinese",
            ]
        }
        _ => &[],
    }
}

pub(crate) fn enrich_tokens(tokens: &[String]) -> Vec<String> {
    let mut expanded = BTreeSet::new();
    for token in tokens {
        expanded.insert(token.clone());
        for alias in token_aliases(token) {
            expanded.insert((*alias).to_string());
        }
        // CJK requests are often one contiguous token. Recognize visual intent
        // independently so a mixed request can still select its other skills.
        if [
            "可视化",
            "交互图",
            "图表",
            "流程图",
            "动态图",
            "动态演示",
            "模拟器",
            "timeline",
            "时间轴",
            "时间线",
        ]
        .iter()
        .any(|keyword| token.contains(keyword))
        {
            for alias in ["visualize", "visual", "interactive", "charts", "diagrams"] {
                expanded.insert(alias.to_string());
            }
        }
        // A contiguous CJK token can describe more than one Office artifact,
        // for example `docx和模型xlsx整理成简报pptx`. `token_aliases` returns
        // one intent family for ordinary queries, so accumulate every Office
        // family independently instead of letting the first match hide the
        // remaining attachment types.
        for (matches, aliases) in [
            (
                [
                    "ppt",
                    "幻灯片",
                    "演示文稿",
                    "演示",
                    "简报",
                    "母版",
                    "讲者备注",
                ]
                .as_slice(),
                ["slides", "deck", "presentation", "pptx"].as_slice(),
            ),
            (
                [
                    "xlsx",
                    "xlsm",
                    "xltx",
                    "xltm",
                    "excel",
                    "电子表格",
                    "工作簿",
                    "工作表",
                    "单元格",
                    "数据透视",
                    "公式",
                ]
                .as_slice(),
                ["spreadsheet", "workbook", "xlsx", "excel"].as_slice(),
            ),
            (
                [
                    "docx",
                    "docm",
                    "dotx",
                    "dotm",
                    "word",
                    "文档",
                    "合同",
                    "备忘录",
                    "批注",
                    "修订",
                ]
                .as_slice(),
                ["report", "document", "docx"].as_slice(),
            ),
        ] {
            if matches.iter().any(|needle| token.contains(needle)) {
                expanded.extend(aliases.iter().map(|alias| (*alias).to_string()));
            }
        }
    }
    expanded.into_iter().collect()
}

fn skill_surface_text(skill: &Skill) -> String {
    let mut parts = vec![
        skill.canonical_name.clone(),
        skill.name.clone(),
        skill.description.clone(),
    ];
    parts.push(skill.content.chars().take(500).collect());
    for resource in &skill.resources {
        parts.push(resource.path.replace(['/', '-', '_', '.'], " "));
    }
    normalize_text(&parts.join(" "))
}

fn lexical_score(token_set: &HashSet<String>, query_tokens: &[String], weight: f32) -> f32 {
    query_tokens
        .iter()
        .filter(|token| token_set.contains(*token))
        .count() as f32
        * weight
}

// Jaro has at most min(a, b) matches and zero transpositions at its
// maximum. Winkler can boost that score by at most 10% of the remaining
// distance per common prefix character, capped at four. Count Unicode
// scalars like strsim and compare in f32 like the score cutoff below.
fn qualifying_similarity(candidate: &str, query: &str, query_len: usize) -> f32 {
    let n = candidate.chars().count();
    let longest = n.max(query_len);
    if longest == 0 {
        return 1.0;
    }
    let prefix = candidate
        .chars()
        .zip(query.chars())
        .take(4)
        .take_while(|(a, b)| a == b)
        .count();
    let jaro_limit = (2.0 + n.min(query_len) as f64 / longest as f64) / 3.0;
    let upper = jaro_limit + 0.1 * prefix as f64 * (1.0 - jaro_limit);
    // Leave a small margin for floating-point rounding at the threshold.
    if (upper as f32) + f32::EPSILON < FUZZY_THRESHOLD {
        return 0.0;
    }
    let similarity = jaro_winkler(candidate, query) as f32;
    if similarity >= FUZZY_THRESHOLD {
        similarity
    } else {
        0.0
    }
}

/// Score a skill against a query using lexical overlap plus fuzzy intent
/// matching so semantic variants like "slide deck" still activate the PPTX
/// skill without exact keyword matches.
fn score_skill(
    skill: &Skill,
    query_tokens: &[String],
    query_normalized: &str,
    requested: bool,
) -> f32 {
    if query_tokens.is_empty() {
        return 0.0;
    }

    let desc_tokens: HashSet<String> = enrich_tokens(&tokenize(&skill.description))
        .into_iter()
        .collect();
    let content_head: String = skill.content.chars().take(600).collect();
    let content_tokens: HashSet<String> = enrich_tokens(&tokenize(&content_head))
        .into_iter()
        .collect();
    let name_tokens: HashSet<String> = enrich_tokens(&tokenize(&format!(
        "{} {}",
        skill.canonical_name, skill.name
    )))
    .into_iter()
    .collect();
    let resource_tokens: HashSet<String> = skill
        .resources
        .iter()
        .flat_map(|resource| tokenize(&resource.path.replace(['/', '-', '_', '.'], " ")))
        .collect();

    let lexical = lexical_score(&desc_tokens, query_tokens, 2.4)
        + lexical_score(&name_tokens, query_tokens, 2.0)
        + lexical_score(&resource_tokens, query_tokens, 1.5)
        + lexical_score(&content_tokens, query_tokens, 1.0);

    let surface = skill_surface_text(skill);
    let phrase = query_tokens
        .iter()
        .filter(|token| surface.contains(token.as_str()))
        .count() as f32
        * 0.35;
    let query_len = query_normalized.chars().count();
    let similarity = |text: &str| qualifying_similarity(text, query_normalized, query_len);
    let fuzzy = similarity(&normalize_text(&skill.name))
        .max(similarity(&normalize_text(&skill.description)))
        .max(similarity(&surface))
        * 3.0;

    // Common editing verbs and output instructions occur in many unrelated
    // workflow manuals. Require a topical hit before loading a built-in body.
    // Preserve weights for topical matches, explicit choices and user skills.
    if skill.builtin
        && !requested
        && fuzzy == 0.0
        && query_normalized.is_ascii()
        && !query_tokens.iter().any(|token| {
            !matches!(
                token.as_str(),
                "the"
                    | "of"
                    | "only"
                    | "in"
                    | "return"
                    | "output"
                    | "with"
                    | "an"
                    | "and"
                    | "or"
                    | "for"
                    | "to"
                    | "as"
                    | "on"
                    | "by"
                    | "from"
                    | "is"
                    | "are"
                    | "please"
                    | "change"
                    | "changes"
                    | "keep"
                    | "leave"
                    | "same"
                    | "rest"
                    | "item"
                    | "items"
                    | "names"
                    | "order"
                    | "answer"
                    | "reply"
                    | "just"
                    | "give"
                    | "me"
            ) && (desc_tokens.contains(token)
                || name_tokens.contains(token)
                || content_tokens.contains(token)
                || resource_tokens.contains(token))
        })
    {
        return 0.0;
    }

    (lexical + phrase + fuzzy) / query_tokens.len() as f32
}

fn fallback_skill_order(a: &Skill, b: &Skill) -> std::cmp::Ordering {
    a.builtin
        .cmp(&b.builtin)
        .then_with(|| a.created_at.cmp(&b.created_at))
        .then_with(|| a.name.cmp(&b.name))
}

fn skill_slug(skill: &Skill) -> String {
    skill.canonical_name.clone()
}

fn normalize_selector(value: &str) -> String {
    value
        .trim()
        .to_lowercase()
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '$'))
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn selector_matches_skill(skill: &Skill, selector: &str) -> bool {
    let selector = selector.trim();
    if selector.is_empty() {
        return false;
    }
    let selector = selector.strip_prefix('$').unwrap_or(selector);
    let selector = selector.strip_prefix('@').unwrap_or(selector);
    let selector_normalized = normalize_selector(selector);
    let slug = skill_slug(skill);
    selector_normalized == normalize_selector(&skill.id)
        || selector_normalized == normalize_selector(&slug)
        || selector_normalized == normalize_selector(&skill.canonical_name)
        || selector_normalized == normalize_selector(&skill.name)
        || selector_normalized == normalize_selector(&skill.interface.display_name)
}

fn is_skill_pinned(skill: &Skill, pinned_skill_ids: &[String]) -> bool {
    pinned_skill_ids
        .iter()
        .any(|id| selector_matches_skill(skill, id))
}

fn is_skill_explicitly_requested(skill: &Skill, query_lower: &str) -> bool {
    let slug = skill_slug(skill).to_lowercase();
    let name = skill.name.to_lowercase();
    let display = skill.interface.display_name.to_lowercase();

    query_lower.contains(&format!("${slug}"))
        || query_lower.contains(&format!("@{slug}"))
        || (!name.trim().is_empty() && query_lower.contains(&name))
        || (!display.trim().is_empty() && query_lower.contains(&display))
}

fn has_explicit_office_artifact_signal(skill: &Skill, query: &str) -> bool {
    let extensions: &[&str] = match skill.id.as_str() {
        "builtin-docx-document-design" => &[".docx", ".docm", ".dotx", ".dotm"],
        "builtin-xlsx-workbook-design" => &[".xlsx", ".xlsm", ".xltx", ".xltm"],
        "builtin-pptx-presentation-design" => &[".pptx", ".pptm", ".potx", ".potm"],
        _ => &[],
    };
    extensions.iter().any(|extension| query.contains(extension))
}

// Both rankings traverse the same catalog in its original order before
// sorting. Cache only lexical/fuzzy scores by position in this turn, never
// by name or ID. Pinned and explicit activation remain separate decisions.
struct TurnScores {
    lower: String,
    normalized: String,
    tokens: Vec<String>,
    scores: Vec<Option<f32>>,
}

impl TurnScores {
    fn new(query: &str, count: usize) -> Self {
        let lower = query.to_lowercase();
        let normalized = lower.split_whitespace().collect::<Vec<_>>().join(" ");
        let tokens = enrich_tokens(&tokenize(&normalized));
        Self {
            lower,
            normalized,
            tokens,
            scores: vec![None; count],
        }
    }

    fn score(&mut self, index: usize, skill: &Skill, requested: bool) -> f32 {
        if self.tokens.len() < 2 {
            return 0.0;
        }
        *self.scores[index]
            .get_or_insert_with(|| score_skill(skill, &self.tokens, &self.normalized, requested))
    }
}

pub fn select_skills_from_pool(skills: Vec<Skill>, query: &str, max_skills: usize) -> Vec<Skill> {
    select_active_skills(&skills, query, max_skills)
}

pub(crate) fn select_active_skills(skills: &[Skill], query: &str, max_skills: usize) -> Vec<Skill> {
    if skills.is_empty() || max_skills == 0 {
        return Vec::new();
    }
    rank_active_skills(
        skills,
        &mut TurnScores::new(query, skills.len()),
        max_skills,
        &[],
    )
}

fn rank_active_skills<'a>(
    skills: impl IntoIterator<Item = &'a Skill>,
    query: &mut TurnScores,
    max_skills: usize,
    pinned: &[String],
) -> Vec<Skill> {
    let mut scored: Vec<(f32, &Skill)> = skills
        .into_iter()
        .enumerate()
        .filter_map(|(index, skill)| {
            if !skill.enabled {
                return None;
            }
            let requested = is_skill_explicitly_requested(skill, &query.lower);
            if !skill.policy.allow_implicit_invocation && !requested {
                return None;
            }
            let explicit = requested
                || has_explicit_office_artifact_signal(skill, &query.lower)
                || (skill.id == "builtin-visual-explanations"
                    && [
                        "interactive chart",
                        "interactive visualization",
                        "interactive table",
                        "what-if",
                        "data visualization",
                        "in-chat",
                        "timeline",
                        "时间轴",
                        "时间线",
                        "nexa ui",
                        "可互动",
                        "交互图",
                        "交互表",
                        "可视化",
                        "动态图",
                        "动态演示",
                    ]
                    .iter()
                    .any(|term| query.normalized.contains(term)));
            let score = if explicit {
                f32::MAX
            } else {
                query.score(index, skill, is_skill_pinned(skill, pinned))
            };
            Some((score, skill))
        })
        .collect();

    let top_score = scored
        .iter()
        .filter(|(score, _)| *score < f32::MAX)
        .map(|(score, _)| *score)
        .fold(0.0_f32, f32::max);
    let has_explicit = scored.iter().any(|(score, _)| *score == f32::MAX);
    if !has_explicit && (query.tokens.len() < 2 || top_score <= 0.05) {
        return Vec::new();
    }

    scored.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.1.builtin.cmp(&b.1.builtin))
            .then_with(|| a.1.name.cmp(&b.1.name))
    });

    let cutoff = (top_score * 0.55).max(0.18);
    scored
        .into_iter()
        .filter(|(score, _)| *score == f32::MAX || *score >= cutoff)
        .take(max_skills)
        .map(|(_, skill)| skill.clone())
        .collect()
}

pub fn select_skills_from_pool_with_pinned(
    skills: Vec<Skill>,
    query: &str,
    max_skills: usize,
    pinned_skill_ids: &[String],
) -> Vec<Skill> {
    if skills.is_empty() || max_skills == 0 {
        return Vec::new();
    }
    select_active_skills_with_pinned(
        &skills,
        &mut TurnScores::new(query, skills.len()),
        max_skills,
        pinned_skill_ids,
    )
}
fn select_active_skills_with_pinned(
    skills: &[Skill],
    query: &mut TurnScores,
    max_skills: usize,
    pinned_skill_ids: &[String],
) -> Vec<Skill> {
    if pinned_skill_ids.is_empty() {
        return rank_active_skills(skills, query, max_skills, pinned_skill_ids);
    }
    if skills.is_empty() || max_skills == 0 {
        return Vec::new();
    }

    let mut by_id = BTreeMap::new();
    for skill in skills.iter().filter(|skill| skill.enabled) {
        by_id.insert(skill.id.as_str(), skill);
    }

    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for id in pinned_skill_ids {
        let id = id.trim();
        if id.is_empty() {
            continue;
        }

        let builtin_alias;
        let skill = if let Some(skill) = by_id.get(id) {
            Some(skill)
        } else if id.starts_with("builtin-") {
            None
        } else {
            builtin_alias = format!("builtin-{id}");
            by_id.get(builtin_alias.as_str())
        };

        if let Some(skill) = skill {
            if seen.insert(skill.id.clone()) {
                out.push((*skill).clone());
                if out.len() >= max_skills {
                    return out;
                }
            }
        }
    }

    let ranked = rank_active_skills(skills, query, max_skills, pinned_skill_ids);
    for skill in ranked {
        if seen.insert(skill.id.clone()) {
            out.push(skill);
            if out.len() >= max_skills {
                break;
            }
        }
    }
    out
}

pub fn select_available_skills_from_pool_with_pinned(
    skills: Vec<Skill>,
    query: &str,
    pinned_skill_ids: &[String],
) -> Vec<Skill> {
    if skills.is_empty() {
        return Vec::new();
    }

    let mut scores = TurnScores::new(query, skills.len());
    rank_available_skills(skills, &mut scores, pinned_skill_ids)
}

fn rank_available_skills<S: std::borrow::Borrow<Skill>>(
    skills: impl IntoIterator<Item = S>,
    query: &mut TurnScores,
    pinned_skill_ids: &[String],
) -> Vec<S> {
    let mut ranked = skills
        .into_iter()
        .enumerate()
        .filter_map(|(index, entry)| {
            let skill = entry.borrow();
            if !skill.enabled {
                return None;
            }
            let pinned = is_skill_pinned(skill, pinned_skill_ids);
            let explicit = is_skill_explicitly_requested(skill, &query.lower);
            if !skill.policy.allow_implicit_invocation && !pinned && !explicit {
                return None;
            }
            let score = query.score(index, skill, pinned || explicit);
            Some((pinned, explicit, score, entry))
        })
        .collect::<Vec<_>>();

    ranked.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal))
            .then_with(|| fallback_skill_order(a.3.borrow(), b.3.borrow()))
    });

    // Pinned and explicit requests precede every implicit match. Move each
    // selected entry exactly once, including when it owns a resource bundle.
    let mut selected = Vec::new();
    let mut seen = BTreeSet::new();
    for (pinned, explicit, score, entry) in ranked {
        if !pinned && !explicit {
            if selected.len() >= MAX_AVAILABLE_SKILL_METADATA {
                break;
            }
            if score <= 0.0 {
                continue;
            }
        }
        if seen.insert(entry.borrow().id.clone()) {
            selected.push(entry);
        }
    }
    selected
}

/// Rank a worker's authorized subset of the shared turn index. Native
/// workers need active bodies only, API workers also use the discovery list.
/// Cloning a skill copies its attachments, so materialize only the winners.
pub fn select_worker_skills(
    skills: &[Skill],
    query: &str,
    allowed_ids: Option<&[String]>,
    active_limit: Option<usize>,
) -> Vec<Skill> {
    if skills.is_empty() || allowed_ids.is_some_and(<[String]>::is_empty) || active_limit == Some(0)
    {
        return Vec::new();
    }
    let allowed = allowed_ids.map(|ids| ids.iter().map(String::as_str).collect::<BTreeSet<_>>());
    let permitted = skills.iter().filter(|skill| {
        allowed
            .as_ref()
            .is_none_or(|ids| ids.contains(skill.id.as_str()))
    });
    let mut scores = TurnScores::new(query, skills.len());
    match active_limit {
        Some(limit) => rank_active_skills(permitted, &mut scores, limit, &[]),
        None => rank_available_skills(permitted, &mut scores, &[])
            .into_iter()
            .cloned()
            .collect(),
    }
}

pub fn select_available_skills_from_pool(skills: Vec<Skill>, query: &str) -> Vec<Skill> {
    select_available_skills_from_pool_with_pinned(skills, query, &[])
}

/// Select prompt metadata and automatically loaded bodies from one catalog generation.
pub fn get_turn_skills(
    db: &Database,
    query: &str,
    max_loaded: usize,
    pinned: &[String],
) -> Result<(Vec<Skill>, Vec<Skill>), CoreError> {
    let skills = db.get_runtime_skills()?;
    if skills.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let mut scores = TurnScores::new(query, skills.len());
    let loaded = select_active_skills_with_pinned(&skills, &mut scores, max_loaded, pinned);
    let available = rank_available_skills(skills, &mut scores, pinned);
    Ok((available, loaded))
}

/// Return the skills active for a given user query.
///
/// Combines built-in (bundled) skills with enabled user skills from the DB,
/// then ranks by keyword overlap against the query. If no skill clearly
/// matches, returns no skills; the model can still call `manage_skill
/// list_skills` when it needs to discover the full catalog.
pub fn get_active_skills_for_query(
    db: &Database,
    query: &str,
    max_skills: usize,
) -> Result<Vec<Skill>, CoreError> {
    let all = db.get_runtime_skills()?;
    Ok(select_skills_from_pool(all, query, max_skills))
}

pub fn get_active_skills_for_query_with_pinned(
    db: &Database,
    query: &str,
    max_skills: usize,
    pinned_skill_ids: &[String],
) -> Result<Vec<Skill>, CoreError> {
    let all = db.get_runtime_skills()?;
    Ok(select_skills_from_pool_with_pinned(
        all,
        query,
        max_skills,
        pinned_skill_ids,
    ))
}

/// Return all skills that may be shown in the prompt as metadata.
///
/// Unlike `get_active_skills_for_query`, this does not inject skill bodies and
/// does not cap to a small number. Prompt rendering owns the final budget. The
/// selector still sorts relevant and pinned skills first, and hides skills whose
/// policy opts out of implicit invocation unless the user explicitly names them
/// or a persona pins them.
pub fn get_available_skills_for_query(db: &Database, query: &str) -> Result<Vec<Skill>, CoreError> {
    let all = db.get_runtime_skills()?;
    Ok(select_available_skills_from_pool(all, query))
}

pub fn get_available_skills_for_query_with_pinned(
    db: &Database,
    query: &str,
    pinned_skill_ids: &[String],
) -> Result<Vec<Skill>, CoreError> {
    let all = db.get_runtime_skills()?;
    Ok(select_available_skills_from_pool_with_pinned(
        all,
        query,
        pinned_skill_ids,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skills::{
        SkillDependencies, SkillInterfaceMetadata, SkillPolicy, SkillResourceFile,
        SkillResourceInfo,
    };

    fn test_skill(id: &str, name: &str, description: &str) -> Skill {
        Skill {
            id: id.to_string(),
            canonical_name: crate::skills::derive_canonical_skill_name(name).unwrap(),
            name: name.to_string(),
            description: description.to_string(),
            content: format!("# {name}\n{description}"),
            enabled: true,
            created_at: "2026-01-01T00:00:00Z".to_string(),
            updated_at: "2026-01-01T00:00:00Z".to_string(),
            builtin: true,
            interface: SkillInterfaceMetadata::default(),
            dependencies: SkillDependencies::default(),
            policy: SkillPolicy::default(),
            source_path: None,
            resources: Vec::<SkillResourceInfo>::new(),
            resource_bundle: Vec::<SkillResourceFile>::new(),
        }
    }

    #[test]
    fn fuzzy_bound_matches_full_jaro_winkler_at_the_cutoff_and_for_unicode() {
        for prefix in ["", "a", "ab", "abc", "abcd", "文档🙂🌐"] {
            for len in [0, 1, 3, 6, 9, 10, 11, 24, 46, 100] {
                let left = format!("{prefix}{}", "a".repeat(len));
                for right in [
                    String::new(),
                    "a".repeat(100),
                    format!("{prefix}{}", "ab".repeat(48)),
                    format!("{prefix}{}", "文".repeat(36)),
                ] {
                    for (a, b) in [(&left, &right), (&right, &left)] {
                        let exact = jaro_winkler(a, b) as f32;
                        assert_eq!(
                            qualifying_similarity(a, b, b.chars().count()),
                            if exact >= 0.82 { exact } else { 0.0 },
                            "{a:?} vs {b:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn only_implicit_builtin_english_format_matches_are_suppressed() {
        let mut skill = test_skill(
            "finance",
            "Ledger",
            &"Keep the output in columns with totals and tax details. ".repeat(5),
        );
        let words = "Return only the output";
        assert!(select_active_skills(std::slice::from_ref(&skill), words, 3).is_empty());
        let followup = "Change the quantity of pears to 7 and leave the rest the same. Return only the item names in descending order.";
        let builtins = super::super::registry::load_builtin_skills();
        assert!(select_active_skills(&builtins, followup, 3).is_empty());
        assert!(select_available_skills_from_pool(vec![skill.clone()], words).is_empty());
        let score = |skill: &Skill, query: &str, protected| {
            let text = normalize_text(query);
            score_skill(skill, &enrich_tokens(&tokenize(&text)), &text, protected)
        };
        for query in ["Return only the tax output", "只给出 the output"] {
            let full = score(&skill, query, true);
            assert!(full > 0.0);
            assert_eq!(score(&skill, query, false), full);
        }
        assert_eq!(
            select_active_skills(std::slice::from_ref(&skill), "$ledger", 1).len(),
            1
        );
        let pins = vec![skill.id.clone()];
        assert_eq!(
            select_skills_from_pool_with_pinned(vec![skill.clone()], words, 1, &pins).len(),
            1
        );
        assert_eq!(
            select_available_skills_from_pool_with_pinned(vec![skill.clone()], words, &pins).len(),
            1
        );
        skill.builtin = false;
        assert!(score(&skill, words, false) > 0.0);
        skill.builtin = true;
        skill.description = format!("{words}!");
        assert!(
            score(&skill, words, false) > 0.0,
            "a strong fuzzy match survives"
        );
    }

    #[test]
    fn shared_scores_preserve_both_rankings_with_pins_aliases_and_disabled_rows() {
        let mut skills = vec![
            test_skill("disabled", "Ignored", "Excel report"),
            test_skill("builtin-pinned", "Pinned", "explicit only"),
            test_skill(
                "builtin-xlsx-workbook-design",
                "Workbook",
                "Excel chart formulas",
            ),
            test_skill("summary", "Summary", "Process chart and worksheet data"),
            test_skill("alternate", "Alternative", "Unrelated task"),
        ];
        skills[0].enabled = false;
        skills[1].policy.allow_implicit_invocation = false;
        skills[3].builtin = false;
        for words in [
            "Return the chart output",
            "Edit the demo.XLSX file",
            "绘制可视化图表",
            "$pinned",
            "",
        ] {
            let ids = |items: Vec<Skill>| items.into_iter().map(|item| item.id).collect::<Vec<_>>();
            let allowed = ["builtin-pinned".to_owned(), "summary".to_owned()];
            let subset = vec![skills[1].clone(), skills[3].clone()];
            assert_eq!(
                ids(select_worker_skills(
                    &skills,
                    words,
                    Some(&allowed),
                    Some(3)
                )),
                ids(select_skills_from_pool(subset.clone(), words, 3))
            );
            assert_eq!(
                ids(select_worker_skills(&skills, words, Some(&allowed), None)),
                ids(select_available_skills_from_pool(subset, words))
            );
            assert!(select_worker_skills(&skills, words, Some(&[]), None).is_empty());
            for pins in [vec![], vec!["pinned".to_owned()]] {
                let mut shared = TurnScores::new(words, skills.len());
                let active = select_active_skills_with_pinned(&skills, &mut shared, 3, &pins);
                let available = rank_available_skills(skills.clone(), &mut shared, &pins);
                assert_eq!(
                    ids(active),
                    ids(select_skills_from_pool_with_pinned(
                        skills.clone(),
                        words,
                        3,
                        &pins
                    ))
                );
                assert_eq!(
                    ids(available),
                    ids(select_available_skills_from_pool_with_pinned(
                        skills.clone(),
                        words,
                        &pins
                    ))
                );
                assert!(shared.scores[0].is_none());
            }
        }
    }

    #[test]
    fn chinese_agent_hit_rate_query_selects_agent_quality_skill() {
        let skills = vec![
            test_skill(
                "agent-quality",
                "agent-quality",
                "Diagnose agent routing, tool selection, evaluation benchmarks, and quality misses.",
            ),
            test_skill(
                "office-document-design",
                "office-document-design",
                "Create polished documents, slides, and spreadsheets.",
            ),
        ];

        let selected = select_skills_from_pool(
            skills,
            "使用 DeepSeek 的情况下命中效率只有 85%，参考 Claude 顶级 agents 看看路由和工具选择。",
            2,
        );

        assert_eq!(
            selected.first().map(|skill| skill.id.as_str()),
            Some("agent-quality")
        );
    }

    #[test]
    fn chinese_frontend_style_query_selects_frontend_skill() {
        let skills = vec![
            test_skill(
                "frontend-design",
                "frontend-design",
                "Improve frontend UI, visual design, layout, styling, color, and interaction polish.",
            ),
            test_skill(
                "research-synthesis",
                "research-synthesis",
                "Synthesize sources into evidence-backed research notes.",
            ),
        ];

        let selected = select_skills_from_pool(
            skills,
            "颜表情被同色的底盖住了，界面样式需要改成透明背景。",
            2,
        );

        assert_eq!(
            selected.first().map(|skill| skill.id.as_str()),
            Some("frontend-design")
        );
    }

    #[test]
    fn available_skill_metadata_is_relevance_ranked_and_bounded() {
        let mut skills = (0..40)
            .map(|index| {
                test_skill(
                    &format!("unrelated-{index:02}"),
                    &format!("Unrelated {index:02}"),
                    "A specialist workflow unrelated to browser interface styling.",
                )
            })
            .collect::<Vec<_>>();
        skills.push(test_skill(
            "frontend-design",
            "Frontend Design",
            "Improve frontend UI layout, styling, color contrast, and interaction polish.",
        ));

        let available = select_available_skills_from_pool(
            skills,
            "fix the frontend UI color contrast and interaction",
        );

        assert_eq!(
            available.first().map(|skill| skill.id.as_str()),
            Some("frontend-design")
        );
        assert!(
            available.len() <= MAX_AVAILABLE_SKILL_METADATA,
            "progressive disclosure must not inject the entire skill catalog"
        );
    }
}
