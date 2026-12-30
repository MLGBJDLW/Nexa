//! Local search inside the currently approved, numbered screen.
//! Neither OCR output nor a UIA title is exported by this path. Only a fixed
//! match category and a position can be attached to the originating view.
use super::{masking, native_image, physical_epoch, platform, Evidence, ScreenMapping};
use crate::{db::Database, privacy::PrivacyLease};
use std::{sync::Mutex, time::Instant};
use unicode_normalization::UnicodeNormalization;
use windows::{
    Globalization::Language,
    Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
    Media::Ocr::OcrEngine,
    Storage::Streams::DataWriter,
};
mod targets;

pub(super) type Matches = Result<(Vec<platform::Hint>, PrivacyLease), &'static str>;
const GROUPS: &[(&str, &[&str])] = &[
    (
        "remaining",
        &[
            "余额",
            "余量",
            "剩余",
            "还剩",
            "可用",
            "balance",
            "remaining",
            "available",
            "left",
        ],
    ),
    (
        "quota",
        &[
            "额度",
            "配额",
            "限额",
            "限量",
            "quota",
            "credits",
            "allowance",
            "limit",
        ],
    ),
    (
        "usage",
        &[
            "用量",
            "用量明细",
            "消耗",
            "已用",
            "usage",
            "consumption",
            "used",
        ],
    ),
    (
        "plan",
        &[
            "套餐",
            "订阅",
            "资源包",
            "tokenplan",
            "token plan",
            "plan",
            "subscription",
        ],
    ),
    (
        "billing",
        &["账单", "计费", "费用", "发票", "billing", "invoice", "cost"],
    ),
    (
        "expiration",
        &[
            "到期",
            "有效期限",
            "过期",
            "expires",
            "expiry",
            "expiration",
        ],
    ),
    ("status", &["状态", "进度", "status", "progress"]),
    ("date", &["日期", "时间", "date", "time"]),
    (
        "usage_detail",
        &[
            "用量详情",
            "用量明细",
            "用量分析",
            "使用明细",
            "套餐用量",
            "配额管理",
            "额度明细",
            "usage details",
            "usage detail",
            "usage analysis",
            "view usage",
            "quota details",
        ],
    ),
];

fn normalize(text: &str) -> String {
    // Preserve word breaks between Latin tokens. OCR frequently spaces
    // Chinese characters, which still need to match as a contiguous label.
    let mut normalized = String::with_capacity(text.len());
    let mut separated = false;
    for ch in text.nfkc().flat_map(char::to_lowercase) {
        if !ch.is_alphanumeric() {
            separated = true;
            continue;
        }
        if separated
            && ch.is_ascii_alphanumeric()
            && normalized
                .as_bytes()
                .last()
                .is_some_and(u8::is_ascii_alphanumeric)
        {
            normalized.push(' ');
        }
        normalized.push(ch);
        separated = false;
    }
    normalized
}

fn contains_term(text: &str, term: &str) -> bool {
    let boundary = |part: Option<&u8>, edge: Option<&u8>| {
        !edge.is_some_and(u8::is_ascii_alphanumeric) || !part.is_some_and(u8::is_ascii_alphanumeric)
    };
    !term.is_empty()
        && text.match_indices(term).any(|(at, _)| {
            boundary(text.as_bytes()[..at].last(), term.as_bytes().first())
                && boundary(text.as_bytes().get(at + term.len()), term.as_bytes().last())
        })
}

#[derive(Clone)]
pub(super) struct Query {
    text: String,
    terms: Vec<usize>,
    intent: targets::Intent,
}

impl Query {
    pub(super) fn new(words: &str) -> Option<Self> {
        let words = crate::control_history::task::request_body(words).trim();
        if words.is_empty() || words.len() > 4096 {
            return None;
        }
        let text = normalize(words);
        let plan_amount = crate::nexa_mode::hybrid::asks_plan_amount(&text);
        let mut terms: Vec<usize> = GROUPS
            .iter()
            .enumerate()
            .filter_map(|(i, (tag, aliases))| {
                ((plan_amount && *tag == "remaining")
                    || aliases.iter().any(|alias| contains_term(&text, alias)))
                .then_some(i)
            })
            .collect();
        // A plan overview often has no balance. Keep the link to its
        // details, without treating a used count or a price as the answer.
        // This provides a possible label only and never authorizes a click.
        let contains = |name| terms.iter().any(|&i| GROUPS[i].0 == name);
        if contains("plan")
            && (contains("quota") || contains("remaining"))
            && !contains("usage_detail")
        {
            if let Some(i) = GROUPS.iter().position(|(tag, _)| *tag == "usage_detail") {
                terms.push(i);
            }
        }
        let intent = targets::Intent::parse(words, &text);
        Some(Self {
            text,
            terms,
            intent,
        })
    }

    pub(super) fn prefer_tabs(&self) -> bool {
        self.intent.tabs
    }
    pub(super) fn search_fields(&self) -> bool {
        self.intent.search
    }

    fn tag(&self, label: &str) -> Option<&'static str> {
        self.tag_for("visual_text", label)
    }

    fn tag_for(&self, role: &str, label: &str) -> Option<&'static str> {
        if label.len() > 180 {
            return None;
        }
        let name = normalize(label);
        if name.chars().count() < 2 || !name.chars().any(char::is_alphabetic) {
            return None;
        }
        if self.intent.reject(&name) {
            return None;
        }
        if let Some(tag) = self.intent.route(role, &name) {
            return Some(tag);
        }
        if self.intent.skip_fallback(role, &name) {
            return None;
        }
        // A browser tab often includes a product name after an em dash.
        // Compare whole English words so "updates" cannot match "date".
        for &i in &self.terms {
            let (tag, aliases) = GROUPS[i];
            if aliases.iter().any(|s| contains_term(&name, s)) {
                return Some(tag);
            }
        }
        // Match an explicitly named app or a custom term without publishing
        // the name. Ignore common function words and all-numeric labels.
        if matches!(
            name.as_str(),
            "my" | "the"
                | "and"
                | "this"
                | "that"
                | "for"
                | "on"
                | "open"
                | "check"
                | "find"
                | "当前"
                | "打开"
                | "页面"
                | "查看"
                | "按钮"
                | "查找"
        ) {
            return None;
        }
        (contains_term(&self.text, &name) && (!name.is_ascii() || name.len() >= 3))
            .then_some("query_term")
    }

    pub(super) fn controls(&self, rows: Vec<platform::Hint>) -> Vec<platform::Hint> {
        rows.into_iter()
            .filter_map(|mut h| {
                h.name = self.tag_for(public_role(h.role), &h.name)?.to_owned();
                Some(h)
            })
            .collect()
    }
}

fn public_role(role: &'static str) -> &'static str {
    if matches!(role, "tab_item_selected" | "tab_item_partial") {
        "tab_item"
    } else {
        role
    }
}

/// Exercise the same per-request classification, ranking and serialization
/// in executor tests without creating a window or reading a live desktop.
#[cfg(test)]
pub(crate) fn test_desktop_hints(
    request: &str,
    elements: &[serde_json::Value],
) -> Vec<serde_json::Value> {
    let Some(query) = Query::new(request) else {
        return Vec::new();
    };
    let rows = elements
        .iter()
        .filter_map(|elm| {
            let role = match elm["role"].as_str()? {
                "tab_item" if elm["selected"] == true => "tab_item_selected",
                "tab_item" => "tab_item",
                "link" => "link",
                "button" => "button",
                "search_box" => "search_box",
                _ => return None,
            };
            let axis = |key: &str| elm[key].as_u64().filter(|v| *v <= 1000).map(|v| v as i32);
            Some(platform::Hint {
                role,
                name: if role == "search_box" {
                    "search_control"
                } else {
                    elm["name"].as_str()?
                }
                .into(),
                center: (axis("x")?, axis("y")?),
            })
        })
        .collect();
    let mut rows = query.controls(rows);
    rank(&mut rows);
    project_matches(rows, |(x, y)| Some((x as u32, y as u32)))
}

pub(super) fn project_matches(
    rows: Vec<platform::Hint>,
    project: impl Fn((i32, i32)) -> Option<(u32, u32)>,
) -> Vec<serde_json::Value> {
    rows.iter()
        .filter(|row| targets::known(&row.name))
        .filter_map(|row| {
            let (x, y) = project(row.center)?;
            let visual = row.role == "visual_text";
            let ambiguous = rows.iter().any(|other| {
                row.name == other.name
                    && (visual == (other.role == "visual_text")
                        || row.role == "tab_item_partial"
                        || other.role == "tab_item_partial")
                    && row.center != other.center
            });
            let mut hint = serde_json::json!({
                "role":public_role(row.role), "match":row.name,
                "source":if visual {"ocr"} else {"uia"},
                "confidence":targets::confidence(row,ambiguous),
                "ambiguous":ambiguous,"x":x,"y":y
            });
            if row.role == "tab_item_selected" {
                hint["selected"] = serde_json::json!(true);
            }
            Some(hint)
        })
        .collect()
}

pub(super) fn safe_category(tag: &str) -> bool {
    targets::known(tag)
}

pub(super) fn rank(rows: &mut Vec<platform::Hint>) {
    const LIMIT: usize = 12;
    // Keep the best match from each category first. Browser tabs often
    // repeat the same product title above the actual page controls.
    let priority = |h: &platform::Hint| match public_role(h.role) {
        "tab_item" if !h.name.starts_with("tab_") => 2,
        "visual_text" => 1,
        _ => 0,
    };
    rows.retain(|h| targets::known(&h.name));
    // A visible caption or a duplicate page heading cannot tell us whether
    // it is a tab. Prefer actual tab roles when available, keeping *all*
    // distinct native matches to mark same-title tabs as ambiguous.
    for category in ["tab_login", "tab_target"] {
        if rows
            .iter()
            .any(|h| matches!(h.role, "tab_item" | "tab_item_selected") && h.name == category)
        {
            rows.retain(|h| h.role != "visual_text" || h.name != category);
        }
    }
    rows.sort_by_key(|h| {
        let rank = targets::ROUTES
            .iter()
            .position(|tag| h.name == *tag)
            .unwrap_or_else(|| {
                targets::ROUTES.len()
                    + GROUPS
                        .iter()
                        .position(|(tag, _)| h.name == *tag)
                        .unwrap_or(GROUPS.len())
            });
        (rank, priority(h), h.center.1, h.center.0)
    });
    let mut kept: Vec<platform::Hint> = Vec::with_capacity(LIMIT);
    let mut extras = Vec::new();
    for row in rows.drain(..) {
        if kept.iter().any(|old| {
            old.name == row.name
                && old.center.0.abs_diff(row.center.0) < 12
                && old.center.1.abs_diff(row.center.1) < 10
        }) {
            continue;
        }
        let count = kept.iter().filter(|old| old.name == row.name).count();
        let limit = if targets::ROUTES.contains(&row.name.as_str()) {
            2
        } else {
            1
        };
        if count >= limit {
            extras.push(row);
        } else if kept.len() < LIMIT {
            kept.push(row);
        }
    }
    extras.sort_by_key(priority);
    for row in extras {
        if kept.len() == LIMIT {
            break;
        }
        if kept.iter().any(|old| {
            old.name == row.name
                && old.center.0.abs_diff(row.center.0) < 12
                && old.center.1.abs_diff(row.center.1) < 10
        }) {
            continue;
        }
        kept.push(row);
    }
    *rows = kept;
}

fn recognizer(languages: &[String], query: &Query) -> Option<OcrEngine> {
    // Cache a language engine only. Do not retain a bitmap, string or result
    // across calls, and never install a language pack or use a remote service.
    static CACHE: Mutex<Option<(String, OcrEngine)>> = Mutex::new(None);
    let prefer = if query.text.chars().any(|c| ('一'..='鿿').contains(&c)) {
        "zh"
    } else {
        "en"
    };
    let mut ordered = languages.iter().take(8).collect::<Vec<_>>();
    ordered.sort_by_key(|code| !code.starts_with(prefer));
    for code in ordered {
        let lang = match code.as_str() {
            "zh" => "zh-Hans-CN",
            "en" => "en-US",
            other => other,
        };
        if lang.len() > 36 || !lang.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            continue;
        }
        if let Some((_, cached)) = CACHE.lock().ok()?.as_ref().filter(|(c, _)| c == lang) {
            return Some(cached.clone());
        }
        let Ok(language) = Language::CreateLanguage(&lang.into()) else {
            continue;
        };
        let Ok(engine) = OcrEngine::TryCreateFromLanguage(&language) else {
            continue;
        };
        *CACHE.lock().ok()? = Some((lang.to_owned(), engine.clone()));
        return Some(engine);
    }
    None
}

fn physical(x: f32, start: u32, origin: i32, span: i32, samples: i32) -> Option<i32> {
    let p = f64::from(x) + f64::from(start);
    if !p.is_finite() || !(0.0..f64::from(samples)).contains(&p) {
        return None;
    }
    origin.checked_add((p * f64::from(span) / f64::from(samples)).floor() as i32)
}

fn recognize(
    (left, top, pixels): (u32, u32, image::GrayImage),
    map: ScreenMapping,
    query: &Query,
    languages: &[String],
    lease: &PrivacyLease,
    valid: impl Fn() -> bool,
) -> Option<Vec<platform::Hint>> {
    let _rt = native_image::Runtime::enter()?;
    let engine = recognizer(languages, query)?;
    if !valid() {
        return None;
    }
    let writer = DataWriter::new().ok()?;
    writer.WriteBytes(pixels.as_raw()).ok()?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &writer.DetachBuffer().ok()?,
        BitmapPixelFormat::Gray8,
        pixels.width() as i32,
        pixels.height() as i32,
    )
    .ok()?;
    let result = engine.RecognizeAsync(&bitmap).ok()?.join().ok()?;
    if !valid() {
        return None;
    }
    let mut rows = Vec::new();
    let lines = result.Lines().ok()?;
    for i in 0..lines.Size().ok()?.min(128) {
        if !valid() {
            return None;
        }
        let line = lines.GetAt(i).ok()?;
        let text = line.Text().ok()?.to_string();
        if text.len() > 512
            || platform::editor::sensitive_field_hint(&text)
            || lease.policy.project_text(&text) != text
            || query.intent.reject_line(&text)
        {
            continue;
        }
        let words = line.Words().ok()?;
        let mut parts = Vec::new();
        for index in 0..words.Size().ok()?.min(48) {
            let word = words.GetAt(index).ok()?;
            let r = word.BoundingRect().ok()?;
            if r.X < 0.
                || r.Y < 0.
                || r.Width < 1.
                || r.Height < 1.
                || r.X + r.Width > pixels.width() as f32
                || r.Y + r.Height > pixels.height() as f32
            {
                continue;
            }
            parts.push((word.Text().ok()?.to_string(), r));
        }
        // Windows can split one Chinese word into several adjacent boxes.
        let mut consumed = 0;
        for (j, (_, first)) in parts.iter().enumerate() {
            if j < consumed {
                continue;
            }
            let mut joined = String::new();
            let routing = query.intent.tabs || query.intent.search;
            let span = if routing { 8 } else { 4 };
            let mut matched = None;
            let mut previous_right = first.X + first.Width;
            for (offset, (part, r)) in parts[j..].iter().take(span).enumerate() {
                if r.X > first.X + first.Width + first.Height * if routing { 16. } else { 4. }
                    || r.X > previous_right + first.Height * 1.5
                {
                    break;
                }
                previous_right = r.X + r.Width;
                if !joined.is_empty() {
                    joined.push(' ');
                }
                joined.push_str(part);
                if let Some(tag) = query.tag(&joined) {
                    // Keep looking after a matching prefix such as a product
                    // name so a longer explicit label can win on the same line.
                    if matched.is_none() || tag != "query_term" {
                        matched = Some((tag, (first.X + previous_right) / 2., j + offset + 1));
                    }
                    if !routing || tag != "query_term" {
                        break;
                    }
                }
            }
            let Some((tag, midpoint, end)) = matched else {
                continue;
            };
            if targets::ROUTES.contains(&tag) {
                consumed = end;
            }
            let x = physical(midpoint, left, map.x, map.width, map.image_width)?;
            let y = physical(
                first.Y + first.Height / 2.,
                top,
                map.y,
                map.height,
                map.image_height,
            )?;
            rows.push(platform::Hint {
                role: "visual_text",
                name: tag.into(),
                center: (x, y),
            });
            if rows.len() >= 48 {
                return Some(rows);
            }
        }
    }
    Some(rows)
}

pub(super) async fn locate(
    frame: Evidence,
    db: Database,
    query: Query,
    expires: Instant,
) -> Matches {
    run(
        frame,
        db,
        query,
        expires,
        |frame| frame.epoch == physical_epoch(),
        |frame| frame.capture_mapping().current(),
    )
    .await
}

async fn run(
    frame: Evidence,
    db: Database,
    query: Query,
    expires: Instant,
    same_input: impl Fn(&Evidence) -> bool + Send + 'static,
    same_layout: impl Fn(&Evidence) -> bool + Send + 'static,
) -> Matches {
    static SLOT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let permit = SLOT.try_acquire().map_err(|_| "busy")?;
    let cancel = crate::agent::CancellationToken::new();
    let _guard = cancel.clone().drop_guard();
    let work = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let current = || !cancel.is_cancelled() && Instant::now() < expires && same_input(&frame);
        if !current() {
            return Err("stale");
        }
        let config = db.load_ocr_config().map_err(|_| "unavailable")?;
        if !config.enabled {
            return Err("disabled");
        }
        let lease = db
            .privacy_lease(&Default::default())
            .map_err(|_| "unavailable")?;
        let valid = || current() && !lease.is_revoked();
        if !valid() || !same_layout(&frame) {
            return Err("stale");
        }
        let pixels = masking::target_luma(&frame).ok_or("skipped")?;
        let rows = recognize(pixels, frame.view, &query, &config.languages, &lease, valid)
            .ok_or("unavailable")?;
        if !valid() || !same_layout(&frame) {
            return Err("stale");
        }
        Ok((rows, lease))
    });
    tokio::time::timeout_at(expires.into(), work)
        .await
        .map_err(|_| "timeout")?
        .map_err(|_| "unavailable")?
}

#[cfg(test)]
mod tests {
    use super::super::tests::desktop_frame;
    use super::*;
    use std::{sync::Arc, time::Duration};

    fn routed(words: &str, labels: &[(&'static str, &str)]) -> Vec<serde_json::Value> {
        let query = Query::new(words).unwrap();
        let rows = labels
            .iter()
            .enumerate()
            .map(|(i, (role, name))| platform::Hint {
                role: *role,
                name: (*name).into(),
                center: (i as i32 * 80 + 20, 50),
            })
            .collect();
        let mut rows = query.controls(rows);
        rank(&mut rows);
        project_matches(rows, |(x, y)| Some((x as u32, y as u32)))
    }

    #[test]
    fn fast_locator_login_tab_needs_the_named_entity_and_reports_ties() {
        let labels = [
            ("button", "登录 - 阿里云"),
            ("tab_item", "Sign in - Tencent Cloud"),
            ("tab_item_selected", "Login — Alibaba Cloud"),
            ("tab_item", "阿里云百炼帮助"),
        ];
        let generic = routed("打开我之前那个登录页", &labels);
        assert_eq!(generic.len(), 2, "{generic:?}");
        assert!(generic.iter().all(|h| h["role"] == "tab_item"
            && h["match"] == "tab_login"
            && h["source"] == "uia"
            && h["confidence"] == "possible"
            && h["ambiguous"] == true));
        let named = routed("打开我之前阿里云的登录页面", &labels);
        assert_eq!(
            named,
            vec![
                serde_json::json!({"role":"tab_item","match":"tab_login","selected":true,
            "source":"uia","confidence":"strong","ambiguous":false,"x":180,"y":50})
            ]
        );
        assert!(routed("打开我之前 GitHub 的登录页", &labels).is_empty());
        let dupes = routed(
            "打开之前阿里云百炼控制台的标签页",
            &[
                ("tab_item", "阿里云百炼控制台"),
                ("tab_item", "阿里云百炼控制台"),
                ("tab_item", "百炼帮助"),
            ],
        );
        assert_eq!(dupes.len(), 2);
        assert!(dupes.iter().all(|hint| hint["ambiguous"] == true));
    }

    #[test]
    fn fast_locator_generic_app_and_document_tabs_prefer_the_requested_subject() {
        let labels = [
            ("tab_item", "项目设置"),
            ("tab_item", "Project history — Team"),
            ("tab_item", "客户月报 — Editor"),
            ("button", "客户月报"),
            ("tab_item", "Help"),
        ];
        for (words, x) in [
            ("回到刚才那个设置页", 20),
            ("打开那个有项目记录的页签", 100),
            ("回到刚才那个有客户月报的标签页", 180),
            ("切换到“客户月报”的文档页签", 180),
        ] {
            let hits = routed(words, &labels);
            assert_eq!(hits.len(), 1, "{words} {hits:?}");
            assert_eq!(hits[0]["match"], "tab_target");
            assert_eq!(hits[0]["x"], x);
            assert!(hits[0].get("name").is_none() && hits[0].get("selected").is_none());
        }
        let exact = routed(
            "切回刚才那个“GitHub 备忘录”的选项卡",
            &[
                ("tab_item", "GitHub 软件仓库"),
                ("tab_item", "GitHub 备忘录 — Editor"),
            ],
        );
        assert_eq!(exact.len(), 1);
        assert_eq!(exact[0]["x"], 100);
    }

    #[test]
    fn fast_locator_official_target_is_neither_the_search_provider_nor_the_followup_term() {
        let hits = routed(
            "我在 Google 搜索框已经输入了北极星，帮我打开官网再搜索 GitHub",
            &[
                ("link", "Google 官方网站"),
                ("link", "GitHub 官方网站"),
                ("link", "北极星官网"),
                ("link", "北极星官网 - 推广"),
            ],
        );
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!(hits[0]["match"], "official_result");
        assert_eq!(hits[0]["x"], 180);
    }

    #[test]
    fn fast_locator_search_and_official_candidates_never_publish_values_or_authorize_input() {
        let words = "我现在 Bing 搜索框已经打了百炼，帮我打开官网并搜索 Token Plan";
        let hits = routed(
            words,
            &[
                ("link", "百炼云服务 - 推广"),
                ("link", "百炼模型帮助文档"),
                ("link", "阿里云百炼官网 · Alibaba Cloud Bailian"),
                ("link", "Bailian Model Studio"),
                ("button", "搜索 Search"),
                ("search_box", "search_control"),
                ("link", "Token Plan 个人版"),
                ("link", "Token Plan 帮助文档"),
                ("button", "搜索记录"),
                ("button", "点击允许"),
                ("link", "其他产品官方网站"),
            ],
        );
        for (tag, x) in [
            ("official_result", 180),
            ("result_link", 260),
            ("search_submit", 340),
            ("search_control", 420),
            ("plan", 500),
        ] {
            assert!(
                hits.iter().any(|h| h["match"] == tag && h["x"] == x),
                "{tag}: {hits:?}"
            );
        }
        assert_eq!(hits.len(), 5, "{hits:?}");
        let serialized = serde_json::to_string(&hits).unwrap();
        for private in [
            "百炼",
            "Bailian",
            "Token",
            "计划",
            "action",
            "controlId",
            "Search",
        ] {
            assert!(!serialized.contains(private));
        }
        let visual = routed(
            words,
            &[("visual_text", "阿里云百炼官网"), ("visual_text", "搜索")],
        );
        assert_eq!(visual.len(), 2);
        assert!(visual.iter().all(|h| h["role"] == "visual_text"
            && h["source"] == "ocr"
            && h["confidence"] == "possible"
            && h["match"] != "search_submit"));
        let typo = "官网 Alibaba CIoud BaiIian";
        let visual = routed(
            words,
            &[
                ("visual_text", typo),
                ("link", typo),
                ("link", "其他产品官网"),
            ],
        );
        assert_eq!(visual.len(), 1);
        assert_eq!(visual[0]["match"], "official_result");
        assert_eq!(visual[0]["source"], "ocr");
    }

    #[test]
    fn fast_locator_truncated_tab_scan_never_claims_uniqueness_or_suppresses_visual_conflicts() {
        let words = "帮我打开刚才那个登录页";
        let single = routed(words, &[("tab_item_partial", "登录 - 阿里云")]);
        assert_eq!(single.len(), 1);
        assert_eq!(single[0]["role"], "tab_item");
        assert_eq!(single[0]["match"], "tab_login");
        assert_eq!(single[0]["confidence"], "possible");
        assert!(single[0].get("selected").is_none());
        let alternatives = routed(
            words,
            &[
                ("tab_item_partial", "登录 - 阿里云"),
                ("visual_text", "登录 - 腾讯云"),
            ],
        );
        assert_eq!(alternatives.len(), 2);
        assert!(alternatives
            .iter()
            .all(|h| h["ambiguous"] == true && h["confidence"] == "possible"));
    }

    #[test]
    fn fast_locator_only_native_tab_roles_can_disambiguate_a_matching_page_heading() {
        let words = "帮我切到之前那个阿里云百炼控制台的标签页";
        let hits = routed(
            words,
            &[
                ("tab_item", "阿里云百炼控制台"),
                ("button", "阿里云百炼控制台"),
                ("visual_text", "阿里云百炼控制台"),
                ("visual_text", "阿里云百炼控制台"),
            ],
        );
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!(hits[0]["confidence"], "strong");
        assert_eq!(hits[0]["ambiguous"], false);
        let visual_only = routed(
            words,
            &[
                ("visual_text", "阿里云百炼控制台"),
                ("visual_text", "阿里云百炼控制台"),
            ],
        );
        assert!(
            visual_only.len() == 2
                && visual_only
                    .iter()
                    .all(|h| h["confidence"] == "possible" && h["ambiguous"] == true)
        );
        let selected = test_desktop_hints(
            words,
            &[
                serde_json::json!({"role":"tab_item","name":"阿里云百炼控制台","x":42,"y":22,"selected":true}),
                serde_json::json!({"role":"tab_item","name":"阿里云百炼控制台","x":1024,"y":22}),
                serde_json::json!({"role":"edit","name":"阿里云百炼控制台","x":400,"y":50}),
            ],
        );
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0]["selected"], true);
        assert_eq!(selected[0]["x"], 42);
    }

    #[test]
    fn fast_locator_keeps_the_route_to_plan_details_but_not_other_accounts_or_used_values() {
        let plan = Query::new("我这个 Token Plan 还剩多少，画个框").unwrap();
        for label in [
            "用量详情",
            "用量明细",
            "查看用量分析",
            "View usage",
            "Usage details",
        ] {
            assert_eq!(plan.tag(label), Some("usage_detail"), "{label}");
        }
        for label in ["已用", "Total used", "付款", "个人账户", "发票"] {
            assert_eq!(plan.tag(label), None, "{label}");
        }
        assert_eq!(Query::new("查一下订单状态").unwrap().tag("用量详情"), None);
    }

    #[test]
    fn fast_locator_respects_query_and_label_word_boundaries_in_mixed_languages() {
        let billing = Query::new("我这个 Token Plan 还能用多少").unwrap();
        assert_eq!(billing.tag("Remaining"), Some("remaining"));
        let query = Query::new("Check the update status of unused credits on this page").unwrap();
        assert_eq!(query.tag("date"), None);
        assert_eq!(query.tag("日期"), None);
        assert_eq!(query.tag("used"), None);
        assert_eq!(query.tag("已用"), None);
        assert_eq!(query.tag("Status"), Some("status"));
        assert_eq!(query.tag("credits"), Some("quota"));
        let exact = Query::new("Find the date and used quota in Project Board").unwrap();
        assert_eq!(exact.tag("Updates"), None);
        assert_eq!(exact.tag("Unused"), None);
        assert_eq!(exact.tag("ＰＲＯＪＥＣＴ-Ｂｏａｒｄ"), Some("query_term"));
        assert_eq!(exact.tag("oard"), None);
        for words in [
            "查看Token Plan的剩余额度",
            "查看Ｔｏｋｅｎ－Ｐｌａｎ的剩余额度",
            "查看TokenPlan的剩余额度",
        ] {
            let query = Query::new(words).unwrap();
            assert_eq!(query.tag("套餐"), Some("plan"));
            assert_eq!(query.tag("Token Plan — portal"), Some("plan"));
            assert_eq!(query.tag("剩 余"), Some("remaining"));
            assert_eq!(query.tag("额 度"), Some("quota"));
            assert_eq!(query.tag("planet"), None);
        }
    }

    #[test]
    fn fast_locator_preserves_category_coverage_and_prefers_page_controls_over_tabs() {
        let row = |name: &str, role: &'static str, x| platform::Hint {
            name: name.into(),
            role,
            center: (x, 30),
        };
        let mut hints: Vec<_> = (0..28)
            .map(|i| row("remaining", "tab_item", i * 30))
            .collect();
        hints.extend([
            row("remaining", "visual_text", 10),
            row("remaining", "button", 810),
            row("remaining", "button", 811),
            row("quota", "visual_text", 620),
            row("plan", "tab_item", 140),
            row("plan", "visual_text", 570),
            row("query_term", "link", 690),
            row("untrusted label", "button", 699),
        ]);
        rank(&mut hints);
        assert_eq!(hints.len(), 12);
        assert_eq!(
            hints[..4]
                .iter()
                .map(|h| (h.name.as_str(), h.role))
                .collect::<Vec<_>>(),
            [
                ("remaining", "button"),
                ("quota", "visual_text"),
                ("plan", "visual_text"),
                ("query_term", "link")
            ]
        );
        assert_eq!(hints.iter().filter(|h| h.center.0 >= 810).count(), 1);
        assert!(hints.iter().all(|h| h.name != "untrusted label"));
    }

    #[test]
    fn fast_locator_finds_only_requested_labels_and_never_forwards_a_name_or_value() {
        let query=Query::new("在当前标签页查看 Token Plan 的剩余额度\n\nComputer Use preferences from the user\n查询发票").unwrap();
        assert_eq!(query.tag("发票"), None);
        assert_eq!(query.tag("123456"), None);
        assert_eq!(query.tag("ＲＥＭＡＩＮＩＮＧ"), Some("remaining"));
        assert_eq!(query.tag("Token Plan — sample organization"), Some("plan"));
        let item = |name: &str, x| platform::Hint {
            name: name.into(),
            role: "button",
            center: (x, 20),
        };
        let mut hints = (0..36).map(|i| item("unrelated", i)).collect::<Vec<_>>();
        hints.extend([
            item("Token Plan", 50),
            item("额度", 90),
            item("余额 123.456", 180),
            item("余额", 182),
        ]);
        let mut selected = query.controls(hints);
        rank(&mut selected);
        assert_eq!(
            selected.iter().map(|h| h.name.as_str()).collect::<Vec<_>>(),
            ["remaining", "quota", "plan"]
        );
        assert_eq!(selected[0].center, (180, 20));
        assert_eq!(physical(200., 50, -1000, 2000, 1000), Some(-500));
        assert_eq!(physical(f32::NAN, 0, 0, 400, 200), None);
    }

    #[test]
    fn fast_locator_ignores_partial_edge_pixels_when_scaling_the_foreground() {
        let mut frame = desktop_frame();
        frame.windows[0].x += 1;
        frame.windows[0].y += 1;
        frame.windows[0].width -= 2;
        frame.windows[0].height -= 2;
        let (x, y, crop) = masking::visible_luma(&frame).unwrap();
        assert_eq!((x, y, crop.dimensions()), (1, 1, (498, 248)));
        assert!(!masking::visible_hint_bounds(&frame, [-999, -49, -810, 35]));
        assert!(masking::visible_hint_bounds(&frame, [-998, -48, -810, 35]));
    }

    #[test]
    fn fast_locator_crops_occluded_background_and_alpha_masked_pixels_before_ocr() {
        let mut frame = desktop_frame();
        let mut cover = frame.windows[0].clone();
        cover.focused = false;
        cover.width = 180;
        cover.id = 71;
        frame.windows.insert(0, cover);
        Arc::make_mut(&mut frame.pixels).put_pixel(125, 60, image::Rgba([23, 52, 11, 0]));
        let (x, y, crop) = masking::visible_luma(&frame).unwrap();
        assert_eq!((x, y, crop.dimensions()), (0, 0, (500, 250)));
        assert_eq!(crop.get_pixel(70, 63)[0], 255);
        assert_eq!(crop.get_pixel(125, 60)[0], 255);
        assert!(crop.get_pixel(155, 65)[0] < 10);
        frame.redacted = true;
        assert!(masking::visible_luma(&frame).is_none());
    }

    #[tokio::test]
    async fn fast_locator_timeout_or_disabled_config_yields_no_labels() {
        let db = Database::open_memory().unwrap();
        db.save_ocr_config(&crate::ocr::OcrConfig {
            enabled: false,
            ..Default::default()
        })
        .unwrap();
        let query = Query::new("check my balance").unwrap();
        let mut frame = desktop_frame();
        frame.epoch = physical_epoch();
        let outcome = locate(
            frame.clone(),
            db.clone(),
            query.clone(),
            Instant::now() + Duration::from_secs(2),
        )
        .await;
        assert!(matches!(outcome, Err("disabled" | "stale")));
        let expired = locate(frame, db, query, Instant::now()).await;
        assert!(matches!(expired, Err("timeout" | "stale")));
    }

    #[tokio::test]
    #[ignore = "needs Playwright Chromium and Windows Simplified Chinese OCR, offline fixture only"]
    async fn fast_locator_checks_handoff_dom_bounds_with_local_windows_ocr() {
        check_handoff_bounds(Duration::from_secs(2)).await;
    }

    #[tokio::test]
    #[ignore = "time-sensitive, run in release mode with Windows Chinese OCR and Playwright"]
    async fn fast_locator_checks_handoff_with_the_live_ocr_deadline() {
        check_handoff_bounds(Duration::from_millis(140)).await;
    }

    // Rendered text under a simulated foreground layer. Check the actual
    // OCR result and its privacy projection together: the tab survives as
    // a direction, never as a selectable point behind the overlay.
    async fn check_shell_exterior(base: &Evidence, db: &Database, query: &Query, budget: Duration) {
        use super::super::{label, shell_scene::Layer};
        let map = base.view;
        let width = map.width as u32;
        for (kind, left, top, w, h) in [
            (Layer::Start, 12u32, 162u32, 520u32, 515u32),
            (Layer::Search, 190, 138, 680, 512),
            (Layer::Taskbar, 0, 672, width, 48),
        ] {
            let mut frame = base.clone();
            frame.displays = Arc::new(vec![[map.x, map.y, map.width, map.height]]);
            let mut front = frame.windows[0].clone();
            frame.windows[0].focused = false;
            front.id = 17;
            front.x += left as i32;
            front.y += top as i32;
            front.width = w;
            front.height = h;
            frame.windows.insert(0, front);
            frame.shell = Some(kind);
            let pixels = Arc::make_mut(&mut frame.pixels);
            for y in top..top + h {
                for x in left..left + w {
                    pixels.put_pixel(x, y, image::Rgba([70, 100, 130, 255]));
                }
            }
            let start = Instant::now();
            let (hits, _) = run(
                frame.clone(),
                db.clone(),
                query.clone(),
                start + budget,
                |_| true,
                |_| true,
            )
            .await
            .unwrap();
            let exterior = frame.outside_matches(&hits);
            assert!(
                exterior
                    .contains(&serde_json::json!({"match":"tab_target","region":"upper_right"})),
                "{kind:?} {width}: {exterior:?}"
            );
            for hit in &hits {
                if frame.outside_region(hit.center).is_some() {
                    assert!(label::project_hint(&frame, &frame.windows[0], hit.center).is_none());
                }
            }
            eprintln!("Desktop {width}x720 {kind:?} outside=upper_right selectable=false us={} budget_ms={}",start.elapsed().as_micros(),budget.as_millis());
            // Same rendered pixels but the exposed background is protected.
            // Leave RGB untouched to prove the alpha mask is obeyed.
            frame.redacted = true;
            frame.windows[1].observation_only = true;
            for (_, y, pixel) in Arc::make_mut(&mut frame.pixels).enumerate_pixels_mut() {
                if y < top {
                    pixel[3] = 0;
                }
            }
            assert!(frame.outside_matches(&hits).is_empty());
            let (hidden, _) = run(
                frame.clone(),
                db.clone(),
                query.clone(),
                Instant::now() + budget,
                |_| true,
                |_| true,
            )
            .await
            .unwrap();
            assert!(
                hidden.is_empty(),
                "{kind:?} protected background produced a match"
            );
        }
    }

    async fn check_handoff_bounds(budget: Duration) {
        use std::{path::Path, process::Stdio};
        let dir = tempfile::tempdir().unwrap();
        let desktop = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/desktop");
        let mut child = tokio::process::Command::new("node")
            .current_dir(&desktop)
            .arg("scripts/capture-browser-handoff.mjs")
            .arg(dir.path())
            .creation_flags(0x08000000)
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        assert!(tokio::time::timeout(Duration::from_secs(60), child.wait())
            .await
            .unwrap()
            .unwrap()
            .success());
        let db = Database::open_memory().unwrap();
        db.save_ocr_config(&crate::ocr::OcrConfig {
            enabled: true,
            languages: vec!["zh".into()],
            ..Default::default()
        })
        .unwrap();
        let goal = "我现在 Bing 搜索框已经打了百炼，帮我打开官网并搜索 Token Plan，看看还剩多少";
        let tabs = "回到刚才那个阿里云百炼控制台的标签页";
        let login = "打开我之前阿里云的登录页面";
        for width in [1024, 1280] {
            let expected: serde_json::Value = serde_json::from_slice(
                &std::fs::read(dir.path().join(format!("{width}.json"))).unwrap(),
            )
            .unwrap();
            for (stage, words, tag, target, decoy) in [
                (
                    "suggestions",
                    goal,
                    "search_control",
                    "submit",
                    Some("suggestion"),
                ),
                ("results", goal, "official_result", "official", Some("ad")),
                ("console", goal, "search_control", "site_query", None),
                ("matches", goal, "plan", "plan", Some("plan_decoy")),
                ("usage_detail", goal, "usage_detail", "usage_detail", None),
                ("remaining", goal, "remaining", "remaining", Some("used")),
                ("tabs", tabs, "tab_target", "tab_target", Some("tab_decoy")),
                ("tabs", login, "tab_login", "tab_login", Some("tab_decoy")),
                (
                    "ambiguous",
                    tabs,
                    "tab_target",
                    "tab_target",
                    Some("tab_decoy"),
                ),
            ] {
                let query = Query::new(words).unwrap();
                let mut frame = desktop_frame();
                let image = image::open(dir.path().join(format!("{width}-{stage}.png")))
                    .unwrap()
                    .into_rgba8();
                assert_eq!(image.dimensions(), (width, 720));
                frame.pixels = Arc::new(image);
                frame.windows.truncate(1);
                frame.windows[0].width = width;
                frame.windows[0].height = 720;
                frame.view.width = width as i32;
                frame.view.image_width = width as i32;
                frame.view.height = 720;
                frame.view.image_height = 720;
                frame.mapping = frame.view;
                let view = frame.view;
                if stage == "tabs" && target == "tab_target" {
                    check_shell_exterior(&frame, &db, &query, budget).await;
                }
                let started = Instant::now();
                let (mut hits, _) = run(
                    frame,
                    db.clone(),
                    query,
                    started + budget,
                    |_| true,
                    |_| true,
                )
                .await
                .unwrap();
                rank(&mut hits);
                let hits = project_matches(hits, |(x, y)| {
                    Some(((x - view.x) as u32, (y - view.y) as u32))
                });
                assert!(hits.iter().all(|hit| hit["role"] == "visual_text"
                    && hit["source"] == "ocr"
                    && hit["confidence"] == "possible"
                    && hit["match"] != "search_submit"
                    && hit.get("selected").is_none()));
                let inside = |name: &str| {
                    let bounds = &expected[stage][name];
                    let contains = |hit: &serde_json::Value, axis: &str, size: &str| {
                        let start = bounds[axis].as_f64().unwrap();
                        (start..=start + bounds[size].as_f64().unwrap())
                            .contains(&hit[axis].as_f64().unwrap())
                    };
                    hits.iter().any(|h| {
                        h["match"] == tag && contains(h, "x", "width") && contains(h, "y", "height")
                    })
                };
                eprintln!(
                    "Chromium {width}x720 {stage} {target}={} us={} budget_ms={}",
                    inside(target),
                    started.elapsed().as_micros(),
                    budget.as_millis()
                );
                assert!(
                    inside(target),
                    "missed {stage}.{target} at {width}: {hits:?}"
                );
                if let Some(decoy) = decoy {
                    assert!(
                        !inside(decoy),
                        "false positive {stage}.{decoy} at {width}: {hits:?}"
                    );
                }
                if stage == "ambiguous" {
                    assert!(hits
                        .iter()
                        .filter(|h| h["match"] == tag)
                        .all(|h| h["ambiguous"] == true));
                }
            }
        }
    }

    #[tokio::test]
    #[ignore = "needs Playwright Chromium and Windows English OCR, local test HTML only"]
    async fn fast_locator_follows_a_plan_from_a_real_browser_render_without_desktop_input() {
        use std::{path::Path, process::Stdio};
        let dir = tempfile::tempdir().unwrap();
        let desktop = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/desktop");
        let mut child = tokio::process::Command::new("node")
            .current_dir(&desktop)
            .arg("scripts/capture-usage-fixture.mjs")
            .arg(dir.path())
            .creation_flags(0x08000000)
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let status = tokio::time::timeout(Duration::from_secs(60), child.wait())
            .await
            .unwrap()
            .unwrap();
        assert!(status.success());
        let db = Database::open_memory().unwrap();
        db.save_ocr_config(&crate::ocr::OcrConfig {
            enabled: true,
            languages: vec!["en".into()],
            ..Default::default()
        })
        .unwrap();
        // One end goal, no intermediate labels or coordinates supplied to
        // the locator. DOM bounds are used only after it returns.
        let query =
            Query::new("我已经打开了这个标签页，查一下 Token Plan 还剩多少并帮我画个框").unwrap();
        for width in [1024, 1280] {
            let expected: serde_json::Value = serde_json::from_slice(
                &std::fs::read(dir.path().join(format!("{width}.json"))).unwrap(),
            )
            .unwrap();
            for (index, target) in ["plan", "usage_detail", "remaining"]
                .iter()
                .copied()
                .enumerate()
            {
                let mut frame = desktop_frame();
                frame.number += index as u64;
                let image = image::open(dir.path().join(format!("{width}-{target}.png")))
                    .unwrap()
                    .into_rgba8();
                assert_eq!(image.dimensions(), (width, 720));
                frame.pixels = Arc::new(image);
                frame.windows.truncate(1);
                frame.windows[0].width = width;
                frame.windows[0].height = 720;
                frame.view.width = width as i32;
                frame.view.image_width = width as i32;
                frame.view.height = 720;
                frame.view.image_height = 720;
                frame.mapping = frame.view;
                let origin = (frame.view.x, frame.view.y);
                let (mut hits, _) = run(
                    frame,
                    db.clone(),
                    query.clone(),
                    Instant::now() + Duration::from_secs(2),
                    |_| true,
                    |_| true,
                )
                .await
                .unwrap();
                rank(&mut hits);
                assert!(hits.iter().all(|hit| hit.role == "visual_text"
                    && !hit.name.contains(|c: char| c.is_ascii_digit())));
                let bounds = &expected[target];
                let inside = |value: i32, axis: &str, size: &str| {
                    let from = bounds[axis].as_f64().unwrap();
                    (from..=from + bounds[size].as_f64().unwrap()).contains(&f64::from(value))
                };
                let correct = hits.iter().any(|hit| {
                    hit.name == target
                        && inside(hit.center.0 - origin.0, "x", "width")
                        && inside(hit.center.1 - origin.1, "y", "height")
                });
                eprintln!("Chromium {width}x720 label={target} inside DOM bounds={correct}");
                assert!(correct, "missed {target} at {width}");
            }
        }
    }

    #[tokio::test]
    #[ignore = "Windows WPF and a locally installed English OCR language, generated pixels only"]
    async fn fast_locator_reads_synthetic_windows_dashboard_without_desktop_capture() {
        use super::super::probe::Worker;
        use std::{
            os::windows::process::CommandExt,
            process::{Command, Stdio},
        };
        struct Fixture(std::process::Child);
        impl Drop for Fixture {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let folder = tempfile::tempdir().unwrap();
        let bitmap = folder.path().join("fixture.png");
        let handles = folder.path().join("handles");
        let mut host = Fixture(
            Command::new("powershell.exe")
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-STA",
                    "-Command",
                    include_str!("locator_fixture.ps1"),
                ])
                .env("NEXA_LOCATOR_FIXTURE", &bitmap)
                .env("NEXA_LOCATOR_HANDLES", &handles)
                .creation_flags(0x08000000)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        let handles = loop {
            if let Ok(text) = std::fs::read_to_string(&handles) {
                let ids = text
                    .split(',')
                    .filter_map(|id| id.parse::<u64>().ok())
                    .collect::<Vec<_>>();
                if ids.len() == 2 {
                    break ids;
                }
            }
            assert!(host.0.try_wait().unwrap().is_none() && Instant::now() < deadline);
            tokio::time::sleep(Duration::from_millis(35)).await;
        };
        let pid = host.0.id();
        let mut pixels = image::open(&bitmap).unwrap().into_rgba8();
        // Match DesktopMapping::read. Only the privacy stage can set a
        // non-opaque alpha value on the GDI capture used by the locator.
        for p in pixels.pixels_mut() {
            p[3] = 255;
        }
        let mut frame = desktop_frame();
        let (w, h) = (pixels.width(), pixels.height());
        frame.pixels = Arc::new(pixels);
        frame.view.width = w as i32;
        frame.view.height = h as i32;
        frame.view.image_width = w as i32;
        frame.view.image_height = h as i32;
        frame.windows[0].width = w;
        frame.windows[0].height = h;
        let db = Database::open_memory().unwrap();
        let lease = db.privacy_lease(&Default::default()).unwrap();
        let query = Query::new("Check my remaining balance on the Token Plan dashboard").unwrap();
        assert!(recognize(
            masking::visible_luma(&frame).unwrap(),
            frame.view,
            &query,
            &["!invalid language!".into()],
            &lease,
            || true
        )
        .is_none());
        let worker = Worker::default();
        let blank = Arc::new(image::RgbaImage::from_pixel(w, h, image::Rgba([255; 4])));
        for (mode, enabled, language) in [
            ("enabled", true, "en"),
            ("disabled", false, "en"),
            ("no-language", true, "!invalid!"),
        ] {
            db.save_ocr_config(&crate::ocr::OcrConfig {
                enabled,
                languages: vec![language.into()],
                ..Default::default()
            })
            .unwrap();
            for (which, &handle) in handles.iter().enumerate() {
                let mut samples = Vec::new();
                let mut matched = 0;
                let mut visited = 0;
                let mut uia_status = Vec::new();
                let mut paired_jpeg = None;
                let mut timings = [Vec::new(), Vec::new()];
                let pairs = if enabled && mode == "enabled" && which == 0 {
                    26
                } else {
                    3
                };
                for n in 0..2 * pairs {
                    let mut next = frame.clone();
                    next.number += n / 2;
                    if which == 1 {
                        next.pixels = blank.clone();
                    }
                    let parallel = (n + n / 2) % 2 == 1;
                    let pixels = next.pixels.clone();
                    let number = next.number;
                    let start = Instant::now();
                    let encode = async move {
                        tokio::task::spawn_blocking(move || {
                            let (data, height) =
                                native_image::encode(&pixels, number, "FULL", None, None).unwrap();
                            assert_eq!(height, 640);
                            (data, start.elapsed())
                        })
                        .await
                        .unwrap()
                    };
                    let inspect = async {
                        let began = Instant::now();
                        let config = db.clone();
                        let rank = query.clone();
                        let uia =
                            worker.run(began + Duration::from_millis(90), move |client, valid| {
                                let policy = config.privacy_lease(&Default::default()).ok()?;
                                let (count, hints) = client.private_fixture_controls(
                                    handle,
                                    pid,
                                    &policy.policy,
                                    valid,
                                )?;
                                Some((count, rank.controls(hints).len()))
                            });
                        // The test substitutes only input and monitor checks for
                        // synthetic offscreen bounds. Nothing can dispatch input.
                        let visual = run(
                            next,
                            db.clone(),
                            query.clone(),
                            began + Duration::from_millis(140),
                            |_| true,
                            |_| true,
                        );
                        tokio::join!(uia, visual)
                    };
                    let ((jpeg, encoded), (uia, result)) = if parallel {
                        tokio::join!(encode, inspect)
                    } else {
                        (encode.await, inspect.await)
                    };
                    let total = start.elapsed();
                    if n % 2 == 0 {
                        paired_jpeg = Some(jpeg);
                    } else {
                        assert_eq!(paired_jpeg.take().as_deref(), Some(jpeg.as_str()));
                    }
                    if n >= 4 {
                        timings[usize::from(parallel)].push(total.as_micros());
                    }
                    match uia {
                        Ok((count, _)) => {
                            // The adjacent fixture must never leak into this
                            // walk, even though both have the same process.
                            assert!(count <= if which == 1 { 0 } else { 7 });
                            visited += count;
                            uia_status.push("ok");
                        }
                        Err(reason) => uia_status.push(reason),
                    }
                    let state = match result {
                        Ok((hits, _)) => {
                            if which == 1 {
                                assert!(hits.is_empty());
                            }
                            if hits.iter().any(|h| {
                                h.name == "remaining"
                                    && (260..540).contains(&(h.center.0 + 1000))
                                    && (170..245).contains(&(h.center.1 + 50))
                            }) {
                                matched += 1;
                            }
                            assert!(!hits
                                .iter()
                                .any(|h| h.name.contains('8') || h.name.contains("secret")));
                            if hits.is_empty() {
                                "empty"
                            } else {
                                "ok"
                            }
                        }
                        Err(reason) => reason,
                    };
                    samples.push((encoded.as_micros(), total.as_micros(), state));
                }
                eprintln!("WPF mode={mode} blank={} visited={visited} matched={matched} UIA={uia_status:?} (JPEG us,total us,OCR) {samples:?}",which==1);
                if which == 0 && mode == "enabled" {
                    for (arm, times) in timings.iter_mut().enumerate() {
                        times.sort_unstable();
                        eprintln!(
                            "WPF arm={arm} n={} p50_us={} p90_us={} total_us={}",
                            times.len(),
                            (times[11] + times[12]) / 2,
                            times[21],
                            times.iter().sum::<u128>()
                        );
                    }
                    assert!(matched >= 1 && visited > 0);
                }
                if mode == "disabled" {
                    assert!(samples.iter().all(|s| s.2 == "disabled"));
                }
                if mode == "no-language" {
                    assert!(samples.iter().all(|s| s.2 == "unavailable"));
                }
            }
        }
    }
}
