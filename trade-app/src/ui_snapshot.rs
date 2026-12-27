//! 无头产品 UI 快照与审美指标 harness（仅测试构建）。
//!
//! 通过 GPUI 的 `HeadlessAppContext` + WGPU 离屏渲染，在不依赖 X11/Wayland
//! 显示服务器的前提下渲染真实 `trade-app` 界面，输出 PNG 截图与机读
//! `manifest.json`，并执行可机检的审美指标（对比度、越界/裁剪/重叠、
//! 间距网格、最小点击区）。
//!
//! 环境变量：
//! - `TRADE_APP_UI_OUT`：产物目录（默认 `target/ui-shots`）；
//! - `TRADE_APP_UI_SIZES`：窗口尺寸列表，形如 `960x760,1280x800,1440x900`；
//! - `TRADE_APP_UI_PAGES`：场景列表（默认全部）；
//! - `TRADE_APP_UI_TASK_ID`：任务 ID，写入 manifest。
//!
//! 由 `teamctl ui capture <task-id>` 调用，产物写入 `docs/tasks/<id>/ui/`。

#![cfg(test)]

use std::{
    borrow::Cow,
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use gpui_kit::component::ThemeMode;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
    AnyWindowHandle, AppContext as _, AtlasKey, AtlasTextureId, Bounds, Context, DevicePixels,
    Entity, Font, FontId, FontMetrics, FontRun, FontWeight, GlyphId, GpuStats, HeadlessAppContext,
    Hsla, LineLayout, MissingGlyphSink, PlatformAtlas, PlatformHeadlessRenderer,
    PlatformTextSystem, Render, RenderGlyphParams, ScaledPixels, Scene, Size, TextRenderingMode,
    Window, px, size,
};
use serde_json::{Value, json};

use crate::app::{AccountTab, Page, StrategyTab, TradeApp};
use crate::ui::metrics::{self, ClipBounds, ElementBox, Violation};
use crate::ui::observation::{self, ElementObservation};
use crate::ui::theme;

/// 默认窗口尺寸矩阵：最小窗口、常规窗口、宽屏窗口。
const DEFAULT_SIZES: &[(f32, f32)] = &[(960.0, 760.0), (1280.0, 800.0), (1440.0, 900.0)];

/// 默认场景矩阵（需与 `agent-team/src/ui.rs` 的 `REQUIRED_UI_PAGES` 保持一致）。
const DEFAULT_SCENARIOS: &[&str] = &[
    "market",
    "market-loading",
    "market-error",
    "account",
    "account-login",
    "account-dialog",
    "strategy",
    "strategy-template",
];

/// 主题矩阵：深色与浅色。
const THEMES: &[ThemeMode] = &[ThemeMode::Dark, ThemeMode::Light];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct GlyphTileKey {
    texture_id: AtlasTextureId,
    tile_id: u32,
}

impl GlyphTileKey {
    fn from_tile(tile: &gpui_kit::AtlasTile) -> Self {
        Self {
            texture_id: tile.texture_id,
            tile_id: tile.tile_id.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct GlyphStyle {
    font_size: f32,
    font_weight: f32,
}

type GlyphStyleMap = Arc<Mutex<HashMap<GlyphTileKey, GlyphStyle>>>;

/// 每个场景必须出现的可交互元素路径（缺失即视为渲染缺陷）。
const REQUIRED_ELEMENTS: &[(&str, &str)] = &[
    ("*", "theme-toggle"),
    ("*", "window-minimize"),
    ("*", "window-maximize"),
    ("*", "window-close"),
    // 数据展示区进入可访问元素树（机检覆盖）：缺失说明可访问性装饰被移除。
    ("*", "network-status-button"),
    ("market", "order-book-card"),
    ("market", "trade-panel"),
    ("market", "market-bottom-panel"),
    ("market", "kline-field-"),
    ("market-loading", "order-book-card"),
    ("market-loading", "trade-panel"),
    ("market-loading", "market-bottom-panel"),
    ("market-error", "order-book-card"),
    ("market-error", "trade-panel"),
    ("account", "account-info-"),
    ("account", "account-profit-card"),
    ("account-login", "login-dialog-overlay"),
    ("account-dialog", "exchange-dialog-overlay"),
    // 弹窗内静态文本显式进入可访问元素树，确保其实际渲染色参与对比度检查。
    ("account-dialog", "exchange-dialog-title"),
    ("account-dialog", "exchange-dialog-description"),
    ("account-dialog", "exchange-dialog-account-kind-label"),
    ("account-dialog", "exchange-dialog-account-name-label"),
    ("account-dialog", "exchange-dialog-api-key-label"),
    ("account-dialog", "exchange-dialog-api-secret-label"),
    ("strategy", "strategy-empty-state"),
    ("strategy-template", "strategy-template-empty-state"),
    ("strategy-template", "strategy-template-open-account"),
];

/// 串行化并发测试，避免两次捕获同时写同一产物目录。
static CAPTURE_LOCK: Mutex<()> = Mutex::new(());

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root")
        .to_path_buf()
}

fn out_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("TRADE_APP_UI_OUT")
        && !dir.trim().is_empty()
    {
        let path = PathBuf::from(dir);
        // 相对路径以工作区根目录为基准：cargo 运行测试时的工作目录是包目录。
        return if path.is_absolute() {
            path
        } else {
            workspace_root().join(path)
        };
    }
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| workspace_root().join("target"));
    target.join("ui-shots")
}

type CaptureMatrix = (Vec<(f32, f32)>, Vec<String>);

fn env_string(name: &str) -> Result<Option<String>, String> {
    match std::env::var(name) {
        Ok(value) => Ok(Some(value)),
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(error) => Err(format!("{name} 不是有效 UTF-8：{error}")),
    }
}

fn parse_sizes(raw: Option<&str>) -> Result<Vec<(f32, f32)>, String> {
    let Some(raw) = raw else {
        return Ok(DEFAULT_SIZES.to_vec());
    };
    let mut parsed = Vec::new();
    for item in raw.split(',') {
        let item = item.trim();
        if item.is_empty() {
            return Err(format!("TRADE_APP_UI_SIZES 含空尺寸条目：{raw:?}"));
        }
        let Some((width, height)) = item.split_once(['x', 'X']) else {
            return Err(format!("无法解析窗口尺寸 `{item}`（期望如 960x760）"));
        };
        let width = width
            .trim()
            .parse::<f32>()
            .map_err(|_| format!("无法解析窗口宽度 `{item}`（期望如 960x760）"))?;
        let height = height
            .trim()
            .parse::<f32>()
            .map_err(|_| format!("无法解析窗口高度 `{item}`（期望如 960x760）"))?;
        if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
            return Err(format!("窗口尺寸 `{item}` 必须为正数"));
        }
        parsed.push((width, height));
    }
    if parsed.is_empty() {
        return Err("TRADE_APP_UI_SIZES 不能为空".to_owned());
    }
    Ok(parsed)
}

fn parse_scenarios(raw: Option<&str>) -> Result<Vec<String>, String> {
    let Some(raw) = raw else {
        return Ok(DEFAULT_SCENARIOS.iter().map(|s| (*s).to_owned()).collect());
    };
    let mut parsed: Vec<String> = Vec::new();
    for item in raw.split(',') {
        let item = item.trim();
        if item.is_empty() {
            return Err(format!("TRADE_APP_UI_PAGES 含空页面条目：{raw:?}"));
        }
        if !DEFAULT_SCENARIOS.contains(&item) {
            return Err(format!(
                "未知页面 `{item}`（可选：{}）",
                DEFAULT_SCENARIOS.join(", ")
            ));
        }
        if !parsed.iter().any(|existing| existing == item) {
            parsed.push(item.to_owned());
        }
    }
    if parsed.is_empty() {
        return Err("TRADE_APP_UI_PAGES 不能为空".to_owned());
    }
    Ok(parsed)
}

fn normalize_role(role: gpui_kit::Role) -> String {
    format!("{role:?}")
        .chars()
        .filter(|c| !matches!(c, '-' | '_' | ' '))
        .flat_map(char::to_lowercase)
        .collect()
}

#[derive(Clone, Copy, Debug)]
struct RectF {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

impl RectF {
    fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x <= self.x + self.width && y >= self.y && y <= self.y + self.height
    }
}

/// 预乘前的 RGBA 浮点颜色，用于按绘制顺序合成实际渲染色。
#[derive(Clone, Copy)]
struct RgbaF {
    r: f32,
    g: f32,
    b: f32,
    a: f32,
}

impl RgbaF {
    const TRANSPARENT: Self = Self {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.0,
    };

    fn from_hsla(color: Hsla) -> Self {
        let rgb = color.to_rgb();
        Self {
            r: rgb.r,
            g: rgb.g,
            b: rgb.b,
            a: rgb.a,
        }
    }

    /// 将自身（src）叠在 `destination`（dst）之上。
    fn over(self, destination: Self) -> Self {
        if self.a <= 0.0 {
            return destination;
        }
        let out_a = self.a + destination.a * (1.0 - self.a);
        if out_a <= 0.0 {
            return Self::TRANSPARENT;
        }
        let mix =
            |src: f32, dst: f32| (src * self.a + dst * destination.a * (1.0 - self.a)) / out_a;
        Self {
            r: mix(self.r, destination.r),
            g: mix(self.g, destination.g),
            b: mix(self.b, destination.b),
            a: out_a,
        }
    }

    fn opaque_rgb(self) -> Option<u32> {
        if self.a <= 0.0 {
            return None;
        }
        let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u32;
        Some((channel(self.r) << 16) | (channel(self.g) << 8) | channel(self.b))
    }
}

fn scaled_rect_contains(bounds: &Bounds<ScaledPixels>, x: f32, y: f32) -> bool {
    let min_x = bounds.origin.x.as_f32();
    let min_y = bounds.origin.y.as_f32();
    x >= min_x
        && x <= min_x + bounds.size.width.as_f32()
        && y >= min_y
        && y <= min_y + bounds.size.height.as_f32()
}

/// 采样绘制顺序 `order_limit`（含同序四边形，先于同序文字绘制）的实际背景色。
fn surface_color_at(scene: &Scene, x: f32, y: f32, order_limit: u32) -> RgbaF {
    let mut color = RgbaF::TRANSPARENT;
    for quad in &scene.quads {
        if quad.order > order_limit {
            break;
        }
        if !scaled_rect_contains(&quad.bounds, x, y)
            || !scaled_rect_contains(&quad.content_mask.bounds, x, y)
        {
            continue;
        }
        let Some(background) = quad.background.as_solid() else {
            continue;
        };
        color = RgbaF::from_hsla(background).over(color);
    }
    color
}

/// 将绘制顺序晚于 `after_order` 的四边形（如模态遮罩）叠加到前景色上。
/// 若被不透明四边形完全遮挡则返回 `None`（该字形实际不可见）。
fn apply_overlays(
    scene: &Scene,
    x: f32,
    y: f32,
    after_order: u32,
    mut color: RgbaF,
) -> Option<RgbaF> {
    for quad in &scene.quads {
        if quad.order <= after_order {
            continue;
        }
        if !scaled_rect_contains(&quad.bounds, x, y)
            || !scaled_rect_contains(&quad.content_mask.bounds, x, y)
        {
            continue;
        }
        let Some(background) = quad.background.as_solid() else {
            continue;
        };
        if background.a >= 0.999 {
            return None;
        }
        color = RgbaF::from_hsla(background).over(color);
    }
    Some(color)
}

/// 已渲染截图的只读像素视图（RGBA8），用于校验字形候选颜色确为实际输出。
struct PixelBuffer<'a> {
    data: &'a [u8],
    width: u32,
    height: u32,
}

impl PixelBuffer<'_> {
    fn min_distance_to(&self, bounds: &Bounds<ScaledPixels>, rgb: u32) -> Option<f32> {
        let target = [
            ((rgb >> 16) & 0xFF) as f32,
            ((rgb >> 8) & 0xFF) as f32,
            (rgb & 0xFF) as f32,
        ];
        let min_x = bounds.origin.x.as_f32().floor().max(0.0) as u32;
        let min_y = bounds.origin.y.as_f32().floor().max(0.0) as u32;
        let max_x = (bounds.origin.x.as_f32() + bounds.size.width.as_f32())
            .ceil()
            .max(0.0)
            .min(self.width as f32) as u32;
        let max_y = (bounds.origin.y.as_f32() + bounds.size.height.as_f32())
            .ceil()
            .max(0.0)
            .min(self.height as f32) as u32;
        let mut minimum: Option<f32> = None;
        for y in min_y..max_y {
            for x in min_x..max_x {
                let index = ((y * self.width + x) * 4) as usize;
                let Some(pixel) = self.data.get(index..index + 3) else {
                    continue;
                };
                let dr = pixel[0] as f32 - target[0];
                let dg = pixel[1] as f32 - target[1];
                let db = pixel[2] as f32 - target[2];
                let distance = (dr * dr + dg * dg + db * db).sqrt();
                minimum = Some(minimum.map_or(distance, |current| current.min(distance)));
            }
        }
        minimum
    }
}

fn rgb_distance(first: u32, second: u32) -> f32 {
    let dr = ((first >> 16) & 0xFF) as f32 - ((second >> 16) & 0xFF) as f32;
    let dg = ((first >> 8) & 0xFF) as f32 - ((second >> 8) & 0xFF) as f32;
    let db = (first & 0xFF) as f32 - (second & 0xFF) as f32;
    (dr * dr + dg * dg + db * db).sqrt()
}

/// 场景中的字形精灵可能包含未实际输出的重复候选（例如解析前默认文字色）；
/// 以截图像素为准，剔除在渲染结果中找不到对应像素的候选。
fn glyph_matches_image(
    pixels: &PixelBuffer<'_>,
    bounds: &Bounds<ScaledPixels>,
    foreground: u32,
    background: u32,
) -> bool {
    let Some(minimum) = pixels.min_distance_to(bounds, foreground) else {
        return false;
    };
    minimum <= rgb_distance(foreground, background) * 0.55 + 16.0
}

struct ElementColors {
    foreground: Option<String>,
    background: Option<String>,
    contrast: Option<f32>,
    contrast_pass: Option<bool>,
    has_text: bool,
    font_size: Option<f32>,
    font_weight: Option<f32>,
}

struct ElementMeta {
    path: String,
    role: Option<String>,
    rect: RectF,
    font_size: Option<f32>,
    font_weight: Option<f32>,
    clip_bounds: Option<ClipBounds>,
    visible: bool,
    disabled: bool,
}

impl ElementMeta {
    fn area(&self) -> f32 {
        self.rect.width * self.rect.height
    }
}

/// 场景字形精灵及其归属元素：归属到包含其中心的最小可见被观察元素，
/// 避免重叠元素（如模态弹窗与底层页面）互相窃取文字颜色。
struct OwnedSprite {
    order: u32,
    cx: f32,
    cy: f32,
    bounds: Bounds<ScaledPixels>,
    mask: Bounds<ScaledPixels>,
    color: Hsla,
    owner_path: String,
    owner_disabled: bool,
    font_size: Option<f32>,
    font_weight: Option<f32>,
}

fn smallest_containing_element(
    elements: &[ElementMeta],
    x: f32,
    y: f32,
    skip_dialog: bool,
) -> Option<&ElementMeta> {
    let mut owner: Option<&ElementMeta> = None;
    for element in elements {
        if skip_dialog && element.role.as_deref() == Some("dialog") {
            continue;
        }
        if !element.visible || !element.rect.contains(x, y) {
            continue;
        }
        let better = match owner {
            None => true,
            Some(current) => {
                let area = element.area();
                let current_area = current.area();
                if (area - current_area).abs() > f32::EPSILON {
                    area < current_area
                } else {
                    element.path.len() > current.path.len()
                }
            }
        };
        if better {
            owner = Some(element);
        }
    }
    owner
}

fn collect_owned_sprites(
    scene: &Scene,
    elements: &[ElementMeta],
    glyph_styles: &HashMap<GlyphTileKey, GlyphStyle>,
) -> Vec<OwnedSprite> {
    let mut sprites = Vec::new();
    let mut push = |order: u32,
                    bounds: &Bounds<ScaledPixels>,
                    mask: &Bounds<ScaledPixels>,
                    color: Hsla,
                    tile: gpui_kit::AtlasTile| {
        let cx = bounds.origin.x.as_f32() + bounds.size.width.as_f32() / 2.0;
        let cy = bounds.origin.y.as_f32() + bounds.size.height.as_f32() / 2.0;
        // 模态遮罩的 Dialog 容器覆盖全窗口，仅作为容器不抢占其下文字归属。
        if let Some(owner) = smallest_containing_element(elements, cx, cy, true) {
            let style = glyph_styles.get(&GlyphTileKey::from_tile(&tile));
            sprites.push(OwnedSprite {
                order,
                cx,
                cy,
                bounds: *bounds,
                mask: *mask,
                color,
                owner_path: owner.path.clone(),
                owner_disabled: owner.disabled,
                font_size: style.map(|style| style.font_size),
                font_weight: style.map(|style| style.font_weight),
            });
        }
    };
    for sprite in &scene.monochrome_sprites {
        push(
            sprite.order,
            &sprite.bounds,
            &sprite.content_mask.bounds,
            sprite.color,
            sprite.tile,
        );
    }
    for sprite in &scene.subpixel_sprites {
        push(
            sprite.order,
            &sprite.bounds,
            &sprite.content_mask.bounds,
            sprite.color,
            sprite.tile,
        );
    }
    sprites
}

fn scaled_clip_bounds(bounds: &Bounds<ScaledPixels>, scale: f32) -> ClipBounds {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    ClipBounds {
        x: bounds.origin.x.as_f32() / scale,
        y: bounds.origin.y.as_f32() / scale,
        width: bounds.size.width.as_f32() / scale,
        height: bounds.size.height.as_f32() / scale,
    }
}

fn clip_area(clip: ClipBounds) -> f32 {
    clip.width * clip.height
}

fn scaled_bounds_within_rect(bounds: &Bounds<ScaledPixels>, rect: RectF) -> bool {
    const TOLERANCE: f32 = 2.0;
    let left = bounds.origin.x.as_f32();
    let top = bounds.origin.y.as_f32();
    let right = left + bounds.size.width.as_f32();
    let bottom = top + bounds.size.height.as_f32();
    left >= rect.x - TOLERANCE
        && top >= rect.y - TOLERANCE
        && right <= rect.x + rect.width + TOLERANCE
        && bottom <= rect.y + rect.height + TOLERANCE
}

fn scaled_bounds_match_rect(bounds: &Bounds<ScaledPixels>, rect: RectF) -> bool {
    const TOLERANCE: f32 = 2.0;
    (bounds.origin.x.as_f32() - rect.x).abs() <= TOLERANCE
        && (bounds.origin.y.as_f32() - rect.y).abs() <= TOLERANCE
        && (bounds.size.width.as_f32() - rect.width).abs() <= TOLERANCE
        && (bounds.size.height.as_f32() - rect.height).abs() <= TOLERANCE
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClipMaskOrigin {
    ExactQuad,
    OwnedPrimitive,
}

/// 从 Scene primitive 的最终 content mask 反查每个元素实际受到的祖先裁剪。
///
/// Scene 中 quad/sprite 的 `content_mask` 已经由 GPUI 在绘制时与所有真实父容器
/// 合并，包括未调用 `observed_ui()` 的滚动容器。因此无需给每个父容器手工加包装。
fn collect_scene_clip_masks(
    scene: &Scene,
    elements: &[ElementMeta],
    scale: f32,
) -> HashMap<String, Vec<(ClipMaskOrigin, ClipBounds)>> {
    let mut masks_by_owner: HashMap<String, Vec<(ClipMaskOrigin, ClipBounds)>> = HashMap::new();
    // 背景/边框 quad 与元素边界精确匹配时，能直接给出该元素自身的祖先 mask。
    // 仅按中心归属会把未观察的父容器背景误算给更大的子元素，因此单列此规则。
    for quad in &scene.quads {
        let clip = scaled_clip_bounds(&quad.content_mask.bounds, scale);
        for element in elements.iter().filter(|element| {
            element.visible && scaled_bounds_match_rect(&quad.bounds, element.rect)
        }) {
            masks_by_owner
                .entry(element.path.clone())
                .or_default()
                .push((ClipMaskOrigin::ExactQuad, clip));
        }
    }
    let mut push_owned = |bounds: &Bounds<ScaledPixels>, mask: &Bounds<ScaledPixels>| {
        let cx = bounds.origin.x.as_f32() + bounds.size.width.as_f32() / 2.0;
        let cy = bounds.origin.y.as_f32() + bounds.size.height.as_f32() / 2.0;
        if let Some(owner) = smallest_containing_element(elements, cx, cy, false)
            && scaled_bounds_within_rect(bounds, owner.rect)
        {
            masks_by_owner.entry(owner.path.clone()).or_default().push((
                ClipMaskOrigin::OwnedPrimitive,
                scaled_clip_bounds(mask, scale),
            ));
        }
    };
    for underline in &scene.underlines {
        push_owned(&underline.bounds, &underline.content_mask.bounds);
    }
    for sprite in &scene.monochrome_sprites {
        push_owned(&sprite.bounds, &sprite.content_mask.bounds);
    }
    for sprite in &scene.subpixel_sprites {
        push_owned(&sprite.bounds, &sprite.content_mask.bounds);
    }
    for sprite in &scene.polychrome_sprites {
        push_owned(&sprite.bounds, &sprite.content_mask.bounds);
    }
    masks_by_owner
}

fn inferred_clip_bounds(
    path: &str,
    rect: RectF,
    masks_by_owner: &HashMap<String, Vec<(ClipMaskOrigin, ClipBounds)>>,
) -> Option<ClipBounds> {
    if let Some(masks) = masks_by_owner.get(path) {
        // 元素自身背景（含 GPUI 为圆角拆分的 quad 分片）优先；圆角分片的
        // 并集边界恢复元素几何与祖先 mask 的交集，避免被内部内容容器的更窄
        // mask 误判为外层控件裁剪。
        let exact_quads: Vec<ClipBounds> = masks
            .iter()
            .filter(|(origin, _)| *origin == ClipMaskOrigin::ExactQuad)
            .map(|(_, clip)| *clip)
            .collect();
        if let Some(combined) = union_clip_bounds(&exact_quads) {
            return Some(combined);
        }
        let owned: Vec<ClipBounds> = masks
            .iter()
            .filter(|(origin, _)| *origin == ClipMaskOrigin::OwnedPrimitive)
            .map(|(_, clip)| *clip)
            .collect();
        if let Some(owned) = union_clip_bounds(&owned) {
            // 无背景控件（如 ghost button）只留下内部 padding/overflow 容器的 mask；
            // 其几何在元素左右或上下两侧同时内缩，不能当成祖先滚动裁剪。
            if !clip_is_internal_inset(owned, rect) {
                return Some(owned);
            }
        }
    }
    let mut best: Option<ClipBounds> = None;
    for (owner, masks) in masks_by_owner {
        if owner == path || !path_is_within(owner, path) {
            continue;
        }
        for (_, mask) in masks {
            if best.is_none_or(|current| clip_area(*mask) > clip_area(current)) {
                best = Some(*mask);
            }
        }
    }
    best
}

fn clip_is_internal_inset(clip: ClipBounds, rect: RectF) -> bool {
    const TOLERANCE: f32 = 2.0;
    let left_inset = clip.x > rect.x + TOLERANCE;
    let right_inset = clip.x + clip.width < rect.x + rect.width - TOLERANCE;
    let top_inset = clip.y > rect.y + TOLERANCE;
    let bottom_inset = clip.y + clip.height < rect.y + rect.height - TOLERANCE;
    (left_inset && right_inset) || (top_inset && bottom_inset)
}

fn clip_covers_rect(clip: ClipBounds, rect: RectF) -> bool {
    const TOLERANCE: f32 = 2.0;
    clip.x <= rect.x + TOLERANCE
        && clip.y <= rect.y + TOLERANCE
        && clip.x + clip.width >= rect.x + rect.width - TOLERANCE
        && clip.y + clip.height >= rect.y + rect.height - TOLERANCE
}

fn union_clip_bounds(masks: &[ClipBounds]) -> Option<ClipBounds> {
    let non_empty: Vec<ClipBounds> = masks
        .iter()
        .copied()
        .filter(|clip| clip_area(*clip) > 0.0)
        .collect();
    let masks = if non_empty.is_empty() {
        masks
    } else {
        non_empty.as_slice()
    };
    let first = *masks.first()?;
    let mut left = first.x;
    let mut top = first.y;
    let mut right = first.x + first.width;
    let mut bottom = first.y + first.height;
    for clip in &masks[1..] {
        left = left.min(clip.x);
        top = top.min(clip.y);
        right = right.max(clip.x + clip.width);
        bottom = bottom.max(clip.y + clip.height);
    }
    Some(ClipBounds {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    })
}

fn apply_scene_clip_masks(
    metas: &mut [ElementMeta],
    observations: &HashMap<String, ElementObservation>,
    scene: &Scene,
    scale: f32,
    window_clip: ClipBounds,
) {
    let masks_by_owner = collect_scene_clip_masks(scene, metas, scale);
    for meta in metas {
        // 精确观察到的元素在 paint 时读取到的 content_mask 已包含所有真实祖先。
        // 仅有间接观察祖先时仍须与 Scene 推导结果相交，以免漏掉中间未包装的滚动容器。
        if observations.contains_key(&meta.path) {
            continue;
        }
        let Some(scene_clip) = inferred_clip_bounds(&meta.path, meta.rect, &masks_by_owner) else {
            if meta.clip_bounds.is_none() {
                meta.clip_bounds = Some(window_clip);
            }
            continue;
        };
        if let Some(observed_clip) = meta.clip_bounds {
            // 只是元素几何本身的圆角/背景 mask 不会增加额外裁剪约束。
            if !clip_covers_rect(scene_clip, meta.rect) {
                meta.clip_bounds = Some(observed_clip.intersect(scene_clip));
            }
        } else {
            meta.clip_bounds = Some(scene_clip);
        }
    }
}

fn path_is_within(path: &str, ancestor: &str) -> bool {
    path == ancestor
        || path
            .strip_prefix(ancestor)
            .is_some_and(|rest| rest.starts_with('/'))
}

struct ScannedSprite {
    ratio: f32,
    foreground: u32,
    background: u32,
    threshold: f32,
    font_size: Option<f32>,
    font_weight: Option<f32>,
}

struct SpriteScan {
    /// 该元素（含后代元素）是否存在适用的文本字形候选。
    has_text: bool,
    /// 通过截图像素校验且相对 WCAG 阈值最危险的候选。
    lowest: Option<ScannedSprite>,
}

#[derive(Clone, Copy)]
enum ContrastMode {
    PerSprite {
        fallback_font_size: Option<f32>,
        fallback_font_weight: Option<f32>,
    },
    Fixed(f32),
}

fn scan_element_sprites(
    scene: &Scene,
    element: &RectF,
    element_path: &str,
    sprites: &[OwnedSprite],
    pixels: &PixelBuffer<'_>,
    contrast_mode: ContrastMode,
) -> SpriteScan {
    let (fixed_threshold, fallback_font_size, fallback_font_weight) = match contrast_mode {
        ContrastMode::PerSprite {
            fallback_font_size,
            fallback_font_weight,
        } => (None, fallback_font_size, fallback_font_weight),
        ContrastMode::Fixed(threshold) => (Some(threshold), None, None),
    };
    let mut scan = SpriteScan {
        has_text: false,
        lowest: None,
    };

    for sprite in sprites {
        if !path_is_within(&sprite.owner_path, element_path) {
            continue;
        }
        // 父容器不继承禁用子控件的文字对比度要求。
        if sprite.owner_disabled && sprite.owner_path != element_path {
            continue;
        }
        if !element.contains(sprite.cx, sprite.cy)
            || !scaled_rect_contains(&sprite.mask, sprite.cx, sprite.cy)
        {
            continue;
        }
        scan.has_text = true;
        let background = surface_color_at(scene, sprite.cx, sprite.cy, sprite.order);
        let Some(background_rgb) = background.opaque_rgb() else {
            continue;
        };
        let Some(foreground) = apply_overlays(
            scene,
            sprite.cx,
            sprite.cy,
            sprite.order,
            RgbaF::from_hsla(sprite.color).over(background),
        ) else {
            continue;
        };
        let Some(foreground_rgb) = foreground.opaque_rgb() else {
            continue;
        };
        // 只接受能在截图像素中找到对应输出的候选；不命中时不猜测颜色。
        if !glyph_matches_image(pixels, &sprite.bounds, foreground_rgb, background_rgb) {
            continue;
        }
        let ratio = metrics::contrast_ratio(foreground_rgb, background_rgb);
        let use_exact_observation_style =
            sprite.owner_path == element_path && fallback_font_size.is_some();
        let font_size = if use_exact_observation_style {
            fallback_font_size
        } else {
            sprite.font_size.or(fallback_font_size)
        };
        let font_weight = if use_exact_observation_style {
            fallback_font_weight
        } else {
            sprite.font_weight.or(fallback_font_weight)
        };
        let threshold =
            fixed_threshold.unwrap_or_else(|| metrics::contrast_threshold(font_size, font_weight));
        let replace = scan
            .lowest
            .as_ref()
            .is_none_or(|current| ratio / threshold < current.ratio / current.threshold);
        if replace {
            scan.lowest = Some(ScannedSprite {
                ratio,
                foreground: foreground_rgb,
                background: background_rgb,
                threshold,
                font_size,
                font_weight,
            });
        }
    }
    scan
}

/// 从渲染场景采集元素实际前景/背景色与逐元素对比度。
///
/// 统计归属到该元素及其子树的文本字形；按绘制顺序合成背景与叠加遮罩，
/// 并用已渲染截图校验候选颜色确实可见。取相对 WCAG 阈值最危险的可见字形
/// 作为元素级对比度。无文本元素只记录元素中心实际表面背景，文本对比度标记为
/// 不适用（`has_text = false`）；存在文本候选但截图像素校验未命中时保留
/// `has_text = true` 且不填前景色，由指标检查判为 P1。
fn collect_element_colors(
    scene: &Scene,
    element: RectF,
    pixels: &PixelBuffer<'_>,
    element_path: &str,
    sprites: &[OwnedSprite],
) -> ElementColors {
    collect_element_colors_inner(
        scene,
        element,
        pixels,
        element_path,
        sprites,
        ContrastMode::PerSprite {
            fallback_font_size: None,
            fallback_font_weight: None,
        },
    )
}

fn collect_element_colors_with_threshold(
    scene: &Scene,
    element: RectF,
    pixels: &PixelBuffer<'_>,
    element_path: &str,
    sprites: &[OwnedSprite],
    contrast_threshold: f32,
) -> ElementColors {
    collect_element_colors_inner(
        scene,
        element,
        pixels,
        element_path,
        sprites,
        ContrastMode::Fixed(contrast_threshold),
    )
}

fn collect_element_colors_for_meta(
    scene: &Scene,
    element: RectF,
    pixels: &PixelBuffer<'_>,
    element_path: &str,
    sprites: &[OwnedSprite],
    font_size: Option<f32>,
    font_weight: Option<f32>,
) -> ElementColors {
    collect_element_colors_inner(
        scene,
        element,
        pixels,
        element_path,
        sprites,
        ContrastMode::PerSprite {
            fallback_font_size: font_size,
            fallback_font_weight: font_weight,
        },
    )
}

fn collect_element_colors_inner(
    scene: &Scene,
    element: RectF,
    pixels: &PixelBuffer<'_>,
    element_path: &str,
    sprites: &[OwnedSprite],
    contrast_mode: ContrastMode,
) -> ElementColors {
    let (fallback_font_size, fallback_font_weight) = match contrast_mode {
        ContrastMode::PerSprite {
            fallback_font_size,
            fallback_font_weight,
        } => (fallback_font_size, fallback_font_weight),
        ContrastMode::Fixed(_) => (None, None),
    };
    let scan = scan_element_sprites(
        scene,
        &element,
        element_path,
        sprites,
        pixels,
        contrast_mode,
    );

    if let Some(candidate) = scan.lowest {
        return ElementColors {
            foreground: Some(format!("#{:06X}", candidate.foreground)),
            background: Some(format!("#{:06X}", candidate.background)),
            contrast: Some((candidate.ratio * 100.0).round() / 100.0),
            contrast_pass: Some(metrics::contrast_passes_with_threshold(
                candidate.ratio,
                candidate.threshold,
            )),
            has_text: true,
            font_size: candidate.font_size.or(fallback_font_size),
            font_weight: candidate.font_weight.or(fallback_font_weight),
        };
    }

    let center_x = element.x + element.width / 2.0;
    let center_y = element.y + element.height / 2.0;
    let background = surface_color_at(scene, center_x, center_y, u32::MAX).opaque_rgb();
    ElementColors {
        foreground: None,
        background: background.map(|background| format!("#{background:06X}")),
        contrast: None,
        contrast_pass: None,
        has_text: scan.has_text,
        font_size: fallback_font_size,
        font_weight: fallback_font_weight,
    }
}

fn element_path(snapshot: &gpui_kit::test::ElementSnapshot) -> String {
    snapshot
        .path()
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("/")
}

fn effective_element_observation(
    path: &str,
    observations: &HashMap<String, ElementObservation>,
) -> ElementObservation {
    if let Some(observation) = observations.get(path) {
        return *observation;
    }
    let mut clip_bounds: Option<ClipBounds> = None;
    for (ancestor, observation) in observations {
        if ancestor == path || !path_is_within(path, ancestor) {
            continue;
        }
        let Some(descendant_clip) = observation.descendant_clip_bounds else {
            continue;
        };
        clip_bounds = Some(match clip_bounds {
            Some(current) => current.intersect(descendant_clip),
            None => descendant_clip,
        });
    }
    ElementObservation {
        clip_bounds,
        ..Default::default()
    }
}

fn to_element_box(
    snapshot: &gpui_kit::test::ElementSnapshot,
    meta: &ElementMeta,
    scene: &Scene,
    scale: f32,
    pixels: &PixelBuffer<'_>,
    sprites: &[OwnedSprite],
) -> ElementBox {
    let bounds = snapshot.bounds();
    let path = element_path(snapshot);
    let x = f32::from(bounds.origin.x);
    let y = f32::from(bounds.origin.y);
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    let colors = collect_element_colors_for_meta(
        scene,
        RectF {
            x: x * scale,
            y: y * scale,
            width: width * scale,
            height: height * scale,
        },
        pixels,
        &path,
        sprites,
        meta.font_size,
        meta.font_weight,
    );
    ElementBox {
        path,
        role: snapshot.role().map(normalize_role),
        label: snapshot.label().map(str::to_owned),
        x,
        y,
        width,
        height,
        font_size: colors.font_size,
        font_weight: colors.font_weight,
        clip_bounds: meta.clip_bounds,
        visible: snapshot.visible(),
        disabled: snapshot.disabled().unwrap_or(false),
        foreground: colors.foreground,
        background: colors.background,
        contrast: colors.contrast,
        contrast_pass: colors.contrast_pass,
        has_text: colors.has_text,
    }
}

fn collect_element_boxes(
    snapshots: &[gpui_kit::test::ElementSnapshot],
    observations: &HashMap<String, ElementObservation>,
    glyph_styles: &HashMap<GlyphTileKey, GlyphStyle>,
    scene: &Scene,
    scale: f32,
    viewport: (f32, f32),
    pixels: &PixelBuffer<'_>,
) -> Vec<ElementBox> {
    let mut metas: Vec<ElementMeta> = snapshots
        .iter()
        .map(|snapshot| {
            let bounds = snapshot.bounds();
            let x = f32::from(bounds.origin.x);
            let y = f32::from(bounds.origin.y);
            let path = element_path(snapshot);
            let observation = effective_element_observation(&path, observations);
            ElementMeta {
                path,
                role: snapshot.role().map(normalize_role),
                rect: RectF {
                    x: x * scale,
                    y: y * scale,
                    width: f32::from(bounds.size.width) * scale,
                    height: f32::from(bounds.size.height) * scale,
                },
                font_size: observation.font_size,
                font_weight: observation.font_weight,
                clip_bounds: observation.clip_bounds,
                visible: snapshot.visible(),
                disabled: snapshot.disabled().unwrap_or(false),
            }
        })
        .collect();
    apply_scene_clip_masks(
        &mut metas,
        observations,
        scene,
        scale,
        ClipBounds {
            x: 0.0,
            y: 0.0,
            width: viewport.0,
            height: viewport.1,
        },
    );
    let sprites = collect_owned_sprites(scene, &metas, glyph_styles);
    snapshots
        .iter()
        .zip(metas.iter())
        .map(|(snapshot, meta)| to_element_box(snapshot, meta, scene, scale, pixels, &sprites))
        .collect()
}

struct FontIdState {
    next_proxy: usize,
    proxies_by_font: HashMap<Font, FontId>,
    inner_by_proxy: HashMap<FontId, FontId>,
    proxy_by_inner: HashMap<FontId, FontId>,
}

impl Default for FontIdState {
    fn default() -> Self {
        Self {
            next_proxy: 1_000_000,
            proxies_by_font: HashMap::new(),
            inner_by_proxy: HashMap::new(),
            proxy_by_inner: HashMap::new(),
        }
    }
}

struct GlyphStyleTextSystem {
    inner: Arc<dyn PlatformTextSystem>,
    font_ids: Mutex<FontIdState>,
    font_weights: Arc<Mutex<HashMap<FontId, f32>>>,
}

impl GlyphStyleTextSystem {
    fn inner_font_id(&self, proxy: FontId) -> FontId {
        self.font_ids
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .inner_by_proxy
            .get(&proxy)
            .copied()
            .unwrap_or(proxy)
    }

    fn inner_glyph_params(&self, params: &RenderGlyphParams) -> RenderGlyphParams {
        RenderGlyphParams {
            font_id: self.inner_font_id(params.font_id),
            ..params.clone()
        }
    }
}

impl PlatformTextSystem for GlyphStyleTextSystem {
    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> gpui_kit::Result<()> {
        self.inner.add_fonts(fonts)?;
        *self
            .font_ids
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = FontIdState::default();
        self.font_weights
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clear();
        Ok(())
    }

    fn set_missing_glyph_sink(&self, sink: Option<Arc<dyn MissingGlyphSink>>) {
        self.inner.set_missing_glyph_sink(sink);
    }

    fn all_font_names(&self) -> Vec<String> {
        self.inner.all_font_names()
    }

    fn font_id(&self, descriptor: &Font) -> gpui_kit::Result<FontId> {
        let proxy = {
            let mut state = self
                .font_ids
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if let Some(proxy) = state.proxies_by_font.get(descriptor) {
                return Ok(*proxy);
            }
            // 无头环境的系统字体不保证存在真实 bold 字重。若原字重解析失败，
            // 仍保留请求的 Font 描述对应的独立 proxy id，使后续 glyph 元数据
            // 能按计算样式判定 700，而栅格化使用可用的正常字重回退字体。
            let inner_font_id = match self.inner.font_id(descriptor) {
                Ok(font_id) => font_id,
                Err(error) => {
                    let mut families = Vec::new();
                    for preferred in [
                        ".SystemUIFont",
                        "Arial",
                        "DejaVu Sans",
                        "Noto Sans",
                        "Ubuntu",
                        "Helvetica",
                        "Segoe UI",
                    ] {
                        families.push(preferred.to_owned());
                    }
                    families.extend(self.inner.all_font_names());
                    families.sort_by_key(|family| {
                        if family == descriptor.family.as_ref() {
                            0
                        } else {
                            1
                        }
                    });
                    families.dedup();
                    families
                        .into_iter()
                        .find_map(|family| {
                            [descriptor.weight, FontWeight::NORMAL]
                                .into_iter()
                                .find_map(|weight| {
                                    self.inner
                                        .font_id(&Font {
                                            family: family.clone().into(),
                                            features: descriptor.features.clone(),
                                            fallbacks: None,
                                            weight,
                                            style: descriptor.style,
                                        })
                                        .ok()
                                })
                        })
                        .ok_or(error)?
                }
            };
            let proxy = FontId(state.next_proxy);
            state.next_proxy += 1;
            state.proxies_by_font.insert(descriptor.clone(), proxy);
            state.inner_by_proxy.insert(proxy, inner_font_id);
            state.proxy_by_inner.entry(inner_font_id).or_insert(proxy);
            proxy
        };
        self.font_weights
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(proxy, descriptor.weight.0);
        Ok(proxy)
    }

    fn prewarm_fonts(&self, font_ids: &[FontId]) {
        let inner_ids: Vec<FontId> = font_ids
            .iter()
            .map(|font_id| self.inner_font_id(*font_id))
            .collect();
        self.inner.prewarm_fonts(&inner_ids);
    }

    fn font_metrics(&self, font_id: FontId) -> FontMetrics {
        self.inner.font_metrics(self.inner_font_id(font_id))
    }

    fn typographic_bounds(
        &self,
        font_id: FontId,
        glyph_id: GlyphId,
    ) -> gpui_kit::Result<Bounds<f32>> {
        self.inner
            .typographic_bounds(self.inner_font_id(font_id), glyph_id)
    }

    fn advance(&self, font_id: FontId, glyph_id: GlyphId) -> gpui_kit::Result<Size<f32>> {
        self.inner.advance(self.inner_font_id(font_id), glyph_id)
    }

    fn glyph_for_char(&self, font_id: FontId, ch: char) -> Option<GlyphId> {
        self.inner.glyph_for_char(self.inner_font_id(font_id), ch)
    }

    fn glyph_raster_bounds(
        &self,
        params: &RenderGlyphParams,
    ) -> gpui_kit::Result<Bounds<DevicePixels>> {
        self.inner
            .glyph_raster_bounds(&self.inner_glyph_params(params))
    }

    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        raster_bounds: Bounds<DevicePixels>,
    ) -> gpui_kit::Result<(Size<DevicePixels>, Vec<u8>)> {
        self.inner
            .rasterize_glyph(&self.inner_glyph_params(params), raster_bounds)
    }

    fn layout_line(&self, text: &str, font_size: gpui_kit::Pixels, runs: &[FontRun]) -> LineLayout {
        let default_weight = runs
            .first()
            .and_then(|run| {
                self.font_weights
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .get(&run.font_id)
                    .copied()
            })
            .unwrap_or(400.0);
        let (inner_runs, inner_to_proxy) = {
            let state = self
                .font_ids
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let mut inner_to_proxy = HashMap::new();
            let mut inner_runs = Vec::with_capacity(runs.len());
            for run in runs {
                let inner = state
                    .inner_by_proxy
                    .get(&run.font_id)
                    .copied()
                    .unwrap_or(run.font_id);
                inner_to_proxy.entry(inner).or_insert(run.font_id);
                inner_runs.push(FontRun {
                    len: run.len,
                    font_id: inner,
                });
            }
            (inner_runs, inner_to_proxy)
        };
        let mut layout = self.inner.layout_line(text, font_size, &inner_runs);
        let mut added_weights = Vec::new();
        {
            let mut state = self
                .font_ids
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            for run in &mut layout.runs {
                if let Some(proxy) = inner_to_proxy
                    .get(&run.font_id)
                    .or_else(|| state.proxy_by_inner.get(&run.font_id))
                    .copied()
                {
                    run.font_id = proxy;
                } else {
                    let proxy = FontId(state.next_proxy);
                    state.next_proxy += 1;
                    state.inner_by_proxy.insert(proxy, run.font_id);
                    state.proxy_by_inner.insert(run.font_id, proxy);
                    run.font_id = proxy;
                    added_weights.push((proxy, default_weight));
                }
            }
        }
        if !added_weights.is_empty() {
            let mut weights = self
                .font_weights
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            for (proxy, weight) in added_weights {
                weights.insert(proxy, weight);
            }
        }
        layout
    }

    fn recommended_rendering_mode(
        &self,
        font_id: FontId,
        font_size: gpui_kit::Pixels,
    ) -> TextRenderingMode {
        self.inner
            .recommended_rendering_mode(self.inner_font_id(font_id), font_size)
    }

    fn glyph_dilation_for_color(&self, color: Hsla) -> u8 {
        self.inner.glyph_dilation_for_color(color)
    }
}

struct GlyphStyleAtlas {
    inner: Arc<dyn PlatformAtlas>,
    font_weights: Arc<Mutex<HashMap<FontId, f32>>>,
    glyph_styles: GlyphStyleMap,
}

impl PlatformAtlas for GlyphStyleAtlas {
    fn get_or_insert_with<'a>(
        &self,
        key: AtlasKey,
        build: &mut dyn FnMut() -> gpui_kit::Result<Option<(Size<DevicePixels>, Cow<'a, [u8]>)>>,
    ) -> gpui_kit::Result<Option<gpui_kit::AtlasTile>> {
        let glyph = match &key {
            AtlasKey::Glyph(params) => Some((params.font_id, params.font_size.as_f32())),
            _ => None,
        };
        let tile = self.inner.get_or_insert_with(key, build)?;
        if let (Some((font_id, font_size)), Some(tile)) = (glyph, tile) {
            let font_weight = self
                .font_weights
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .get(&font_id)
                .copied()
                .unwrap_or(400.0);
            self.glyph_styles
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .insert(
                    GlyphTileKey::from_tile(&tile),
                    GlyphStyle {
                        font_size,
                        font_weight,
                    },
                );
        }
        Ok(tile)
    }

    fn remove(&self, key: &AtlasKey) {
        self.inner.remove(key);
    }

    fn remove_where(&self, predicate: &mut dyn FnMut(&AtlasKey) -> bool) {
        self.inner.remove_where(predicate);
    }

    fn texture_bytes(&self, texture_id: AtlasTextureId) -> usize {
        self.inner.texture_bytes(texture_id)
    }

    fn take_glyphs_invalidated(&self) -> bool {
        self.inner.take_glyphs_invalidated()
    }

    fn contains(&self, key: &AtlasKey) -> bool {
        self.inner.contains(key)
    }
}

struct GlyphStyleRenderer {
    inner: Box<dyn PlatformHeadlessRenderer>,
    atlas: Arc<GlyphStyleAtlas>,
}

impl GlyphStyleRenderer {
    #[allow(
        clippy::arc_with_non_send_sync,
        reason = "PlatformHeadlessRenderer::sprite_atlas 的公开返回类型就是 Arc<dyn PlatformAtlas>"
    )]
    fn new(
        inner: Box<dyn PlatformHeadlessRenderer>,
        font_weights: Arc<Mutex<HashMap<FontId, f32>>>,
        glyph_styles: GlyphStyleMap,
    ) -> Self {
        let atlas = Arc::new(GlyphStyleAtlas {
            inner: inner.sprite_atlas(),
            font_weights,
            glyph_styles,
        });
        Self { inner, atlas }
    }
}

impl PlatformHeadlessRenderer for GlyphStyleRenderer {
    fn render_scene_to_image(
        &mut self,
        scene: &Scene,
        size: Size<DevicePixels>,
    ) -> gpui_kit::Result<image::RgbaImage> {
        self.inner.render_scene_to_image(scene, size)
    }

    fn render_scene(&mut self, scene: &Scene, size: Size<DevicePixels>) -> gpui_kit::Result<()> {
        self.inner.render_scene(scene, size)
    }

    fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        self.atlas.clone()
    }

    fn take_gpu_stats(&mut self) -> gpui_kit::Result<GpuStats> {
        self.inner.take_gpu_stats()
    }
}

fn context() -> (HeadlessAppContext, GlyphStyleMap) {
    let font_weights = Arc::new(Mutex::new(HashMap::new()));
    let glyph_styles = Arc::new(Mutex::new(HashMap::new()));
    let text_system: Arc<dyn PlatformTextSystem> = Arc::new(GlyphStyleTextSystem {
        inner: gpui_kit::platform::current_platform(true).text_system(),
        font_ids: Mutex::default(),
        font_weights: font_weights.clone(),
    });
    let renderer_font_weights = font_weights;
    let renderer_glyph_styles = glyph_styles.clone();
    let mut cx = HeadlessAppContext::with_platform(
        text_system,
        Arc::new(gpui_kit::assets::Assets),
        move || {
            let Some(inner) = gpui_kit::platform::current_headless_renderer()? else {
                return Ok(None);
            };
            Ok(Some(Box::new(GlyphStyleRenderer::new(
                inner,
                renderer_font_weights.clone(),
                renderer_glyph_styles.clone(),
            ))))
        },
    );
    cx.update(gpui_kit::init);
    (cx, glyph_styles)
}

struct Shell {
    app: Entity<TradeApp>,
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui_kit::IntoElement {
        self.app.clone()
    }
}

fn apply_scenario(app: &Entity<TradeApp>, cx: &mut gpui_kit::App, scenario: &str, mode: ThemeMode) {
    app.update(cx, |app, cx| {
        app.theme = mode;
        app.page = match scenario {
            "account" | "account-login" | "account-dialog" => Page::Account,
            "strategy" | "strategy-template" => Page::Strategy,
            _ => Page::Market,
        };
        app.account_tab = AccountTab::Management;
        app.strategy_tab = if scenario == "strategy-template" {
            StrategyTab::Templates
        } else {
            StrategyTab::Config
        };
        app.exchange_dialog = if scenario == "account-dialog" {
            Some(crate::account_store::ExchangeProvider::Binance)
        } else {
            None
        };
        app.session.close_login_dialog();
        if scenario == "account-login" {
            app.session.open_login_dialog();
        }
        app.market.update(cx, |panel, _| match scenario {
            "market" => panel.apply_ui_fixture(),
            "market-loading" => panel.apply_ui_loading_fixture(),
            "market-error" => panel.apply_ui_error_fixture(),
            _ => panel.reset_ui_fixture(),
        });
        cx.notify();
    });
}

fn environment_platform() -> String {
    format!("{}-headless", std::env::consts::OS)
}

fn environment_text_system() -> &'static str {
    if cfg!(target_os = "linux") {
        "cosmic-text"
    } else if cfg!(target_os = "macos") {
        "core-text"
    } else if cfg!(target_os = "windows") {
        "directwrite"
    } else {
        "platform-text"
    }
}

fn build_manifest(task_id: String, shots: Vec<Value>, failures: Vec<String>) -> Value {
    let pass = failures.is_empty();
    json!({
        "schemaVersion": 1,
        "taskId": task_id,
        "generatedAt": chrono::Utc::now().to_rfc3339(),
        "environment": {
            "platform": environment_platform(),
            "renderer": "wgpu-offscreen",
            "textSystem": environment_text_system(),
        },
        "shots": shots,
        "failures": failures,
        "pass": pass,
    })
}

/// 执行一次完整的无头捕获，返回 manifest JSON。
fn capture() -> Value {
    let _guard = CAPTURE_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let out_dir = out_dir();
    fs::create_dir_all(&out_dir).expect("create ui output dir");

    let task_id = std::env::var("TRADE_APP_UI_TASK_ID").unwrap_or_default();
    let matrix = (|| -> Result<CaptureMatrix, String> {
        let sizes_raw = env_string("TRADE_APP_UI_SIZES")?;
        let pages_raw = env_string("TRADE_APP_UI_PAGES")?;
        Ok((
            parse_sizes(sizes_raw.as_deref())?,
            parse_scenarios(pages_raw.as_deref())?,
        ))
    })();
    let (sizes, scenarios) = match matrix {
        Ok(matrix) => matrix,
        Err(error) => return build_manifest(task_id, Vec::new(), vec![error]),
    };

    let mut failures: Vec<String> = Vec::new();
    let mut shots: Vec<Value> = Vec::new();

    for (width, height) in &sizes {
        // 每个窗口尺寸使用独立上下文与新窗口：离屏渲染目标尺寸在窗口创建时确定，
        // 运行时 resize 不会扩展渲染区域（会产生未渲染的黑边）。
        let (mut cx, glyph_style_map) = context();
        cx.update(|cx| theme::apply_theme(ThemeMode::Dark, cx));
        let app_slot: std::rc::Rc<std::cell::RefCell<Option<Entity<TradeApp>>>> =
            std::rc::Rc::new(std::cell::RefCell::new(None));
        let app_slot_for_build = app_slot.clone();
        let window = cx
            .open_window(size(px(*width), px(*height)), move |window, cx| {
                let app = cx.new(|cx| TradeApp::new_for_test(window, cx));
                *app_slot_for_build.borrow_mut() = Some(app.clone());
                cx.new(|_| Shell { app })
            })
            .unwrap_or_else(|error| {
                panic!("无头离屏渲染不可用（renderer_unavailable）：{error:#}");
            });
        let handle: AnyWindowHandle = window.into();
        let app = app_slot.borrow_mut().take().expect("app entity");
        cx.simulate_window_scale_factor_change(handle, 1.0);

        for scenario in &scenarios {
            for mode in THEMES {
                let palette = theme::palette(*mode);
                // 切换主题与场景：只更新状态与主题 token，不重建视图。
                cx.update(|cx| theme::apply_theme(*mode, cx));
                cx.update(|cx| apply_scenario(&app, cx, scenario, *mode));
                cx.update_window(handle, |_, window, cx| {
                    observation::reset_element_observations();
                    window.refresh();
                    window.render_frame(cx);
                    window.render_frame(cx);
                })
                .expect("apply scenario and render window");

                let image = match cx.capture_screenshot(handle) {
                    Ok(image) => image,
                    Err(error) => {
                        failures.push(format!(
                            "renderer_unavailable: {scenario}-{}-{width:.0}x{height:.0}: {error:#}",
                            palette.name
                        ));
                        continue;
                    }
                };
                let pixel_buffer = PixelBuffer {
                    data: image.as_raw(),
                    width: image.width(),
                    height: image.height(),
                };
                let glyph_styles = glyph_style_map
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .clone();
                let elements: Vec<ElementBox> = cx
                    .update_window(handle, |_, window, _| {
                        let scale = window.scale_factor();
                        let scene = window.rendered_scene();
                        let snapshots = window.elements();
                        let observations = observation::snapshot_element_observations();
                        collect_element_boxes(
                            &snapshots,
                            &observations,
                            &glyph_styles,
                            scene,
                            scale,
                            (*width, *height),
                            &pixel_buffer,
                        )
                    })
                    .expect("collect elements");
                let file_name = format!("{scenario}-{}-{width:.0}x{height:.0}.png", palette.name);
                let path = out_dir.join(&file_name);
                image.save(&path).expect("save screenshot png");

                let scale = cx
                    .update_window(handle, |_, window, _| window.scale_factor())
                    .unwrap_or(1.0);
                let mut violations: Vec<Violation> =
                    metrics::check_elements(&elements, *width, *height);
                let expected_width = (width * scale).round() as u32;
                let expected_height = (height * scale).round() as u32;
                if image.width() != expected_width || image.height() != expected_height {
                    violations.push(Violation {
                        kind: "render".to_owned(),
                        severity: "P1".to_owned(),
                        element: file_name.clone(),
                        message: format!(
                            "截图尺寸 {}x{} 与期望 {}x{} 不一致",
                            image.width(),
                            image.height(),
                            expected_width,
                            expected_height
                        ),
                        value: 0.0,
                    });
                }
                let mut seen = std::collections::HashSet::new();
                let mut black = 0usize;
                let total = (image.width() * image.height()).max(1) as usize;
                for pixel in image.pixels() {
                    if pixel.0[0] == 0 && pixel.0[1] == 0 && pixel.0[2] == 0 {
                        black += 1;
                    }
                    if seen.len() <= 64 {
                        seen.insert(pixel.0);
                    }
                }
                let colors = seen.len();
                if colors < 8 {
                    violations.push(Violation {
                        kind: "render".to_owned(),
                        severity: "P1".to_owned(),
                        element: file_name.clone(),
                        message: format!("截图疑似空白（仅有 {colors} 种颜色）"),
                        value: colors as f32,
                    });
                }
                // 主题配色不含纯黑，出现纯黑像素即说明渲染区域未覆盖窗口（黑边）。
                let black_ratio = black as f32 / total as f32;
                if black_ratio > 0.005 {
                    violations.push(Violation {
                        kind: "render".to_owned(),
                        severity: "P1".to_owned(),
                        element: file_name.clone(),
                        message: format!(
                            "渲染区域未覆盖窗口：纯黑像素 {black} / {total}（{:.1}%）",
                            black_ratio * 100.0
                        ),
                        value: black_ratio * 100.0,
                    });
                }
                violations.extend(metrics::check_token_contrast(palette));
                violations.extend(metrics::check_contrast(&elements));

                let paths: Vec<&str> = elements
                    .iter()
                    .map(|element| element.path.as_str())
                    .collect();
                for (scenario_filter, required) in REQUIRED_ELEMENTS {
                    if *scenario_filter != "*" && *scenario_filter != scenario.as_str() {
                        continue;
                    }
                    if !paths.iter().any(|path| path.contains(required)) {
                        failures.push(format!(
                            "缺少必需元素 `{required}`：{scenario}-{}-{width:.0}x{height:.0}",
                            palette.name
                        ));
                    }
                }

                // 逐元素实际渲染色对比度（manifest elements 之外提供汇总视图）。
                let contrast: Vec<Value> = elements
                    .iter()
                    .filter(|element| element.visible)
                    .map(|element| {
                        json!({
                            "element": element.describe(),
                            "path": element.path,
                            "foreground": element.foreground,
                            "background": element.background,
                            "ratio": element.contrast,
                            "threshold": metrics::contrast_threshold(
                                element.font_size,
                                element.font_weight,
                            ),
                            "fontSize": element.font_size,
                            "fontWeight": element.font_weight,
                            "pass": element.contrast_pass,
                            "hasText": element.has_text,
                        })
                    })
                    .collect();
                let token_contrast: Vec<Value> = palette
                    .contrast_pairs()
                    .into_iter()
                    .map(|(pair, foreground, background)| {
                        let ratio = metrics::contrast_ratio(foreground, background);
                        json!({
                            "pair": pair,
                            "foreground": format!("#{foreground:06X}"),
                            "background": format!("#{background:06X}"),
                            "ratio": (ratio * 100.0).round() / 100.0,
                            "threshold": metrics::CONTRAST_THRESHOLD,
                            "pass": metrics::contrast_passes(ratio),
                        })
                    })
                    .collect();

                let blocking = metrics::blocking(&violations);
                if blocking {
                    failures.push(format!(
                        "存在阻断级(P1)审美指标违规：{scenario}-{}-{width:.0}x{height:.0}",
                        palette.name
                    ));
                }

                shots.push(json!({
                    "page": scenario,
                    "theme": palette.name,
                    "window": { "width": width, "height": height, "scale": scale },
                    "screenshot": file_name,
                    "pixelSize": { "width": image.width(), "height": image.height() },
                    "elements": elements,
                    "metrics": {
                        "contrast": contrast,
                        "tokenContrast": token_contrast,
                        "violations": violations,
                        "blocking": blocking,
                        "uniqueColors": colors,
                        "pureBlackRatio": (black_ratio * 10000.0).round() / 10000.0,
                    },
                }));
            }
        }
    }

    build_manifest(task_id, shots, failures)
}

fn capture_and_write() -> Value {
    let manifest = capture();
    let out_dir = out_dir();
    let path = out_dir.join("manifest.json");
    let text = serde_json::to_string_pretty(&manifest).expect("serialize manifest");
    fs::write(&path, text).expect("write manifest");
    manifest
}

fn summarize_failures(manifest: &Value) -> String {
    let mut lines = Vec::new();
    if let Some(failures) = manifest.get("failures").and_then(Value::as_array) {
        for failure in failures {
            lines.push(format!("- {}", failure.as_str().unwrap_or_default()));
        }
    }
    if let Some(shots) = manifest.get("shots").and_then(Value::as_array) {
        for shot in shots {
            let Some(violations) = shot
                .get("metrics")
                .and_then(|metrics| metrics.get("violations"))
                .and_then(Value::as_array)
            else {
                continue;
            };
            for violation in violations {
                let kind = violation.get("kind").and_then(Value::as_str).unwrap_or("");
                let severity = violation
                    .get("severity")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let element = violation
                    .get("element")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let message = violation
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                lines.push(
                    format!(
                        "- [{}][{}] {} {}: {}",
                        shot.get("page").and_then(Value::as_str).unwrap_or(""),
                        shot.get("theme").and_then(Value::as_str).unwrap_or(""),
                        severity,
                        kind,
                        element
                    ) + if message.is_empty() { "" } else { message },
                );
            }
        }
    }
    lines.join("\n")
}

#[cfg_attr(
    target_os = "windows",
    ignore = "gpui_platform_windows 无头模式无图形/文本后端与离屏渲染器，无法生成截图"
)]
#[test]
fn ui_snapshot_renders_matrix() {
    let manifest = capture_and_write();
    let shots = manifest
        .get("shots")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    assert!(shots > 0, "无头快照未产出任何截图：{manifest:#}");
    let failures = manifest
        .get("failures")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    assert_eq!(
        failures,
        0,
        "无头快照存在失败项：\n{}",
        summarize_failures(&manifest)
    );
    let environment = manifest.get("environment").expect("manifest environment");
    let expected_platform = format!("{}-headless", std::env::consts::OS);
    assert_eq!(
        environment.get("platform").and_then(Value::as_str),
        Some(expected_platform.as_str())
    );
    assert!(
        environment
            .get("textSystem")
            .and_then(Value::as_str)
            .is_some_and(|value| !value.is_empty())
    );
    let first_shot = manifest.pointer("/shots/0").expect("manifest first shot");
    assert!(
        first_shot
            .pointer("/metrics/tokenContrast")
            .and_then(Value::as_array)
            .is_some_and(|pairs| pairs.len() == 28)
    );
    let first_element = first_shot
        .pointer("/elements/0")
        .expect("manifest first element");
    let foreground = first_element
        .get("foreground")
        .and_then(Value::as_str)
        .expect("元素缺少 actual foreground");
    let background = first_element
        .get("background")
        .and_then(Value::as_str)
        .expect("元素缺少 actual background");
    assert!(foreground.starts_with('#') && background.starts_with('#'));
    assert!(
        first_element
            .get("contrast")
            .and_then(Value::as_f64)
            .is_some()
    );
    assert!(first_element.get("pass").and_then(Value::as_bool).is_some());
    assert!(
        first_element
            .get("has_text")
            .and_then(Value::as_bool)
            .is_some()
    );
    assert!(
        first_shot
            .pointer("/metrics/contrast/0/ratio")
            .and_then(Value::as_f64)
            .is_some()
    );

    // 弹窗内静态文本标签必须进入元素树，并带有通过像素校验的实际渲染色。
    let dialog_labels = [
        "exchange-dialog-title",
        "exchange-dialog-description",
        "exchange-dialog-account-kind-label",
        "exchange-dialog-account-name-label",
        "exchange-dialog-api-key-label",
        "exchange-dialog-api-secret-label",
    ];
    let mut found_dialog_shot = false;
    for shot in manifest
        .get("shots")
        .and_then(Value::as_array)
        .expect("manifest shots")
    {
        if shot.get("page").and_then(Value::as_str) != Some("account-dialog") {
            continue;
        }
        found_dialog_shot = true;
        let elements = shot
            .get("elements")
            .and_then(Value::as_array)
            .expect("shot elements");
        for id in dialog_labels {
            let element = elements
                .iter()
                .find(|element| {
                    element
                        .get("path")
                        .and_then(Value::as_str)
                        .is_some_and(|path| path.contains(id))
                })
                .unwrap_or_else(|| panic!("弹窗缺少可观测文本元素 `{id}`"));
            assert_eq!(
                element.get("has_text").and_then(Value::as_bool),
                Some(true),
                "弹窗文本元素 `{id}` 应记录文本字形：{element:#}"
            );
            assert!(
                element
                    .get("foreground")
                    .and_then(Value::as_str)
                    .is_some_and(|color| color.starts_with('#')),
                "弹窗文本元素 `{id}` 缺少实际前景色：{element:#}"
            );
            assert!(
                element
                    .get("background")
                    .and_then(Value::as_str)
                    .is_some_and(|color| color.starts_with('#')),
                "弹窗文本元素 `{id}` 缺少实际背景色：{element:#}"
            );
            assert!(
                element.get("pass").and_then(Value::as_bool).is_some(),
                "弹窗文本元素 `{id}` 缺少对比度结论：{element:#}"
            );
        }
    }
    assert!(found_dialog_shot, "manifest 缺少 account-dialog 场景截图");

    // 加载态必须进入默认矩阵：行情未就绪时买卖按钮禁用并展示加载提示。
    let mut found_loading_shot = false;
    for shot in manifest
        .get("shots")
        .and_then(Value::as_array)
        .expect("manifest shots")
    {
        if shot.get("page").and_then(Value::as_str) != Some("market-loading") {
            continue;
        }
        found_loading_shot = true;
        let elements = shot
            .get("elements")
            .and_then(Value::as_array)
            .expect("shot elements");
        for id in ["trade-side-buy", "trade-side-sell"] {
            let button = elements
                .iter()
                .find(|element| {
                    element
                        .get("path")
                        .and_then(Value::as_str)
                        .is_some_and(|path| path.ends_with(id))
                })
                .unwrap_or_else(|| panic!("加载态缺少买卖按钮 `{id}`"));
            assert_eq!(
                button.get("disabled").and_then(Value::as_bool),
                Some(true),
                "加载态下 `{id}` 应禁用：{button:#}"
            );
        }
    }
    assert!(found_loading_shot, "manifest 缺少 market-loading 场景截图");

    // 应用登录弹窗必须进入默认矩阵并可被观察到。
    let mut found_login_dialog_shot = false;
    for shot in manifest
        .get("shots")
        .and_then(Value::as_array)
        .expect("manifest shots")
    {
        if shot.get("page").and_then(Value::as_str) != Some("account-login") {
            continue;
        }
        found_login_dialog_shot = true;
        let elements = shot
            .get("elements")
            .and_then(Value::as_array)
            .expect("shot elements");
        let overlay = elements
            .iter()
            .find(|element| {
                element
                    .get("path")
                    .and_then(Value::as_str)
                    .is_some_and(|path| path.contains("login-dialog-overlay"))
            })
            .expect("应用登录弹窗缺少 login-dialog-overlay 元素");
        assert_eq!(
            overlay.get("visible").and_then(Value::as_bool),
            Some(true),
            "应用登录弹窗遮罩应可见：{overlay:#}"
        );
    }
    assert!(
        found_login_dialog_shot,
        "manifest 缺少 account-login 场景截图"
    );

    // 策略模板页空态必须进入默认矩阵（本 PR 修改了模板空态与主操作）。
    let mut found_strategy_template_shot = false;
    for shot in manifest
        .get("shots")
        .and_then(Value::as_array)
        .expect("manifest shots")
    {
        if shot.get("page").and_then(Value::as_str) != Some("strategy-template") {
            continue;
        }
        found_strategy_template_shot = true;
        let elements = shot
            .get("elements")
            .and_then(Value::as_array)
            .expect("shot elements");
        for id in [
            "strategy-template-empty-state",
            "strategy-template-open-account",
        ] {
            assert!(
                elements.iter().any(|element| {
                    element
                        .get("path")
                        .and_then(Value::as_str)
                        .is_some_and(|path| path.contains(id))
                }),
                "策略模板场景缺少元素 `{id}`"
            );
        }
    }
    assert!(
        found_strategy_template_shot,
        "manifest 缺少 strategy-template 场景截图"
    );

    // 未包装滚动容器内的控件也必须从 Scene 最终 content mask 得到裁剪边界。
    let mut found_scroll_controls = false;
    for shot in manifest
        .get("shots")
        .and_then(Value::as_array)
        .expect("manifest shots")
    {
        if shot.get("page").and_then(Value::as_str) != Some("account") {
            continue;
        }
        let elements = shot
            .get("elements")
            .and_then(Value::as_array)
            .expect("shot elements");
        for id in ["login-binance-subaccount", "save-exchange-proxy"] {
            let element = elements
                .iter()
                .find(|element| {
                    element
                        .get("path")
                        .and_then(Value::as_str)
                        .is_some_and(|path| path.ends_with(id))
                })
                .unwrap_or_else(|| panic!("账户滚动区缺少控件 `{id}`"));
            assert!(
                element
                    .get("clip_bounds")
                    .is_some_and(|clip| !clip.is_null()),
                "未包装滚动容器控件 `{id}` 缺少实际裁剪边界：{element:#}"
            );
            found_scroll_controls = true;
        }
    }
    assert!(found_scroll_controls, "manifest 缺少 account 滚动区场景");

    // 真实 manifest 中必须有由实际 glyph 样式命中的 WCAG 大字号 3:1 分支。
    let large_text_3_to_1 = manifest
        .get("shots")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .flat_map(|shot| {
            shot.pointer("/metrics/contrast")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
        })
        .any(|entry| {
            let threshold = entry.get("threshold").and_then(Value::as_f64);
            let font_size = entry.get("fontSize").and_then(Value::as_f64);
            let font_weight = entry.get("fontWeight").and_then(Value::as_f64);
            threshold == Some(3.0)
                && font_size.is_some_and(|size| size >= 18.66)
                && font_weight.is_some_and(|weight| weight >= 700.0)
        });
    assert!(
        large_text_3_to_1,
        "真实 manifest 未发现使用实际字号/字重命中 WCAG 3:1 阈值的大字号元素"
    );
}

#[cfg_attr(
    target_os = "windows",
    ignore = "gpui_platform_windows 无头模式无图形/文本后端与离屏渲染器，无法生成截图"
)]
#[test]
fn ui_aesthetic_gate() {
    let manifest = capture_and_write();
    let pass = manifest
        .get("pass")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    assert!(
        pass,
        "ui-aesthetic 门禁未通过：\n{}",
        summarize_failures(&manifest)
    );
    println!(
        "ui-aesthetic: {} 张截图全部通过指标检查（输出目录 {}）",
        manifest
            .get("shots")
            .and_then(Value::as_array)
            .map_or(0, Vec::len),
        out_dir().display()
    );
}

#[cfg_attr(
    target_os = "windows",
    ignore = "gpui_platform_windows 无头模式无图形/文本后端与离屏渲染器，无法生成截图"
)]
#[test]
fn labeled_text_elements_are_observed() {
    // 回归：带 id + Role::Label + aria_label/aria_value 并调用 observed_ui() 的文本容器
    // 必须进入无头观察元素树，供 manifest 与机检（越界/重叠/网格）使用。
    use crate::ui::observation::UiObservationExt as _;
    use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _, Styled as _};
    struct Probe;
    impl Render for Probe {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui_kit::IntoElement {
            gpui_kit::div()
                .id("probe-text")
                .role(gpui_kit::Role::Label)
                .aria_label("最新价")
                .aria_value("44310.99")
                .w(px(120.))
                .h(px(20.))
                .text_2xl()
                .observed_ui()
        }
    }
    let (mut cx, _) = context();
    let window = cx
        .open_window(size(px(300.), px(200.)), |_, cx| cx.new(|_| Probe))
        .expect("open");
    let handle: AnyWindowHandle = window.into();
    let elements = cx
        .update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window.elements()
        })
        .expect("elements");
    let observed = elements
        .iter()
        .find(|element| element.label() == Some("最新价"))
        .expect("labeled text element should be observed");
    assert_eq!(observed.value(), Some("44310.99"));
    assert_eq!(observed.bounds().size.width, px(120.));
    assert_eq!(observed.bounds().size.height, px(20.));
    let observations = observation::snapshot_element_observations();
    let metadata = observations
        .get(&element_path(observed))
        .expect("observed element metadata");
    assert_eq!(metadata.font_size, Some(24.0));
    assert_eq!(metadata.font_weight, Some(400.0));
    assert_eq!(
        metadata.clip_bounds,
        Some(ClipBounds {
            x: 0.0,
            y: 0.0,
            width: 300.0,
            height: 200.0,
        })
    );
}

#[cfg_attr(
    target_os = "windows",
    ignore = "gpui_platform_windows 无头模式无图形/文本后端与离屏渲染器，无法生成截图"
)]
#[test]
fn unwrapped_scroll_container_clip_is_collected_from_scene() {
    use gpui_kit::base::TestSupportExt as _;
    use gpui_kit::{
        InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _, Styled as _,
        black, div, white,
    };

    struct Probe;
    impl Render for Probe {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui_kit::IntoElement {
            div().size_full().p(px(20.)).child(
                div()
                    .id("unwrapped-scroll")
                    .w(px(120.))
                    .h(px(60.))
                    .overflow_hidden()
                    .bg(black())
                    .child(
                        div()
                            .id("clipped-child")
                            .role(gpui_kit::Role::Button)
                            .aria_label("滚动裁切子元素")
                            .w(px(160.))
                            .h(px(100.))
                            .rounded_md()
                            .bg(white())
                            .test_support(),
                    ),
            )
        }
    }

    let (mut cx, glyph_styles) = context();
    let window = cx
        .open_window(size(px(300.), px(200.)), |_, cx| cx.new(|_| Probe))
        .expect("open");
    let handle: AnyWindowHandle = window.into();
    cx.simulate_window_scale_factor_change(handle, 1.0);
    cx.update_window(handle, |_, window, cx| {
        observation::reset_element_observations();
        window.refresh();
        window.render_frame(cx);
        window.render_frame(cx);
    })
    .expect("render probe");
    let image = cx.capture_screenshot(handle).expect("capture screenshot");
    let pixels = PixelBuffer {
        data: image.as_raw(),
        width: image.width(),
        height: image.height(),
    };
    let glyph_styles = glyph_styles
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    let boxes = cx
        .update_window(handle, |_, window, _| {
            let scene = window.rendered_scene();
            let snapshots = window.elements();
            let observations = observation::snapshot_element_observations();
            let boxes = collect_element_boxes(
                &snapshots,
                &observations,
                &glyph_styles,
                scene,
                window.scale_factor(),
                (300.0, 200.0),
                &pixels,
            );
            let child = boxes
                .iter()
                .find(|element| element.path.contains("clipped-child"))
                .expect("clipped child snapshot");
            assert!(
                !observations.contains_key(&child.path),
                "探针子元素必须保持未包装，才能验证 Scene 自动采集"
            );
            assert_eq!(
                child.clip_bounds,
                Some(ClipBounds {
                    x: 20.0,
                    y: 20.0,
                    width: 120.0,
                    height: 60.0,
                })
            );
            let violations = metrics::check_overflow(&boxes, 300.0, 200.0);
            assert!(
                violations.iter().any(|violation| {
                    violation.kind == "clipped" && violation.element.contains("滚动裁切子元素")
                }),
                "应检测到未包装滚动容器对子元素的真实裁切：{violations:#?}"
            );
            boxes
        })
        .expect("collect probe elements");
    assert!(!boxes.is_empty());
}

#[cfg_attr(
    target_os = "windows",
    ignore = "gpui_platform_windows 无头模式无图形/文本后端与离屏渲染器，无法生成截图"
)]
#[test]
fn unobserved_large_text_style_is_collected_from_glyph_scene() {
    use gpui_kit::base::TestSupportExt as _;
    use gpui_kit::{
        InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _, Styled as _,
        black, div, white,
    };

    struct Probe;
    impl Render for Probe {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui_kit::IntoElement {
            div().size_full().p(px(20.)).bg(white()).child(
                div()
                    .id("unobserved-large-text")
                    .role(gpui_kit::Role::Label)
                    .aria_label("大字号 3:1")
                    .w(px(200.))
                    .h(px(40.))
                    .bg(white())
                    .text_size(px(20.))
                    .font_weight(gpui_kit::FontWeight::BOLD)
                    .text_color(black())
                    .child("大字号")
                    .test_support(),
            )
        }
    }

    let (mut cx, glyph_styles) = context();
    let window = cx
        .open_window(size(px(300.), px(200.)), |_, cx| cx.new(|_| Probe))
        .expect("open");
    let handle: AnyWindowHandle = window.into();
    cx.simulate_window_scale_factor_change(handle, 1.0);
    cx.update_window(handle, |_, window, cx| {
        observation::reset_element_observations();
        window.refresh();
        window.render_frame(cx);
        window.render_frame(cx);
    })
    .expect("render probe");
    let image = cx.capture_screenshot(handle).expect("capture screenshot");
    let pixels = PixelBuffer {
        data: image.as_raw(),
        width: image.width(),
        height: image.height(),
    };
    let glyph_styles = glyph_styles
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    let boxes = cx
        .update_window(handle, |_, window, _| {
            let scene = window.rendered_scene();
            let snapshots = window.elements();
            let observations = observation::snapshot_element_observations();
            let boxes = collect_element_boxes(
                &snapshots,
                &observations,
                &glyph_styles,
                scene,
                window.scale_factor(),
                (300.0, 200.0),
                &pixels,
            );
            let label = boxes
                .iter()
                .find(|element| element.path.contains("unobserved-large-text"))
                .expect("large text snapshot");
            assert!(
                !observations.contains_key(&label.path),
                "探针文本必须不使用 observed_ui 包装"
            );
            assert_eq!(label.font_size, Some(20.0));
            assert_eq!(label.font_weight, Some(700.0));
            assert_eq!(
                metrics::contrast_threshold(label.font_size, label.font_weight),
                metrics::LARGE_TEXT_CONTRAST_THRESHOLD
            );
            assert_eq!(label.contrast_pass, Some(true), "{label:#?}");
            boxes
        })
        .expect("collect probe elements");
    assert!(!boxes.is_empty());
}

fn synthetic_bounds(x: f32, y: f32, width: f32, height: f32) -> Bounds<ScaledPixels> {
    Bounds {
        origin: gpui_kit::point(ScaledPixels(x), ScaledPixels(y)),
        size: gpui_kit::size(ScaledPixels(width), ScaledPixels(height)),
    }
}

fn synthetic_scene(background: u32) -> Scene {
    let mut scene = Scene::default();
    let bounds = synthetic_bounds(0.0, 0.0, 64.0, 64.0);
    scene.quads.push(gpui_kit::Quad {
        order: 0,
        bounds,
        content_mask: gpui_kit::ContentMask { bounds },
        background: gpui_kit::rgb(background).into(),
        ..Default::default()
    });
    scene
}

fn synthetic_pixels(mark: Option<(u32, u32, u32)>) -> Vec<u8> {
    let mut data = vec![255_u8; 64 * 64 * 4];
    if let Some((x, y, rgb)) = mark {
        let index = ((y * 64 + x) * 4) as usize;
        data[index] = ((rgb >> 16) & 0xFF) as u8;
        data[index + 1] = ((rgb >> 8) & 0xFF) as u8;
        data[index + 2] = (rgb & 0xFF) as u8;
    }
    data
}

fn synthetic_sprite(color: u32, x: f32, y: f32, owner_path: &str) -> OwnedSprite {
    OwnedSprite {
        order: 1,
        cx: x + 2.0,
        cy: y + 2.0,
        bounds: synthetic_bounds(x, y, 4.0, 4.0),
        mask: synthetic_bounds(0.0, 0.0, 64.0, 64.0),
        color: gpui_kit::rgb(color).into(),
        owner_path: owner_path.to_owned(),
        owner_disabled: false,
        font_size: None,
        font_weight: None,
    }
}

fn colored_box(path: &str, role: &str, colors: ElementColors) -> crate::ui::metrics::ElementBox {
    crate::ui::metrics::ElementBox {
        path: path.to_owned(),
        role: Some(role.to_owned()),
        label: None,
        x: 0.0,
        y: 0.0,
        width: 64.0,
        height: 64.0,
        font_size: colors.font_size,
        font_weight: colors.font_weight,
        clip_bounds: None,
        visible: true,
        disabled: false,
        foreground: colors.foreground,
        background: colors.background,
        contrast: colors.contrast,
        contrast_pass: colors.contrast_pass,
        has_text: colors.has_text,
    }
}

#[test]
fn element_color_collection_rejects_unverified_sprites_and_textless_surfaces() {
    let scene = synthetic_scene(0xFFFFFF);
    let rect = RectF {
        x: 0.0,
        y: 0.0,
        width: 64.0,
        height: 64.0,
    };

    // 文本候选颜色（#CCCCCC）在截图像素中不存在：不得回退猜测颜色，必须判为缺失。
    let sprite = synthetic_sprite(0xCCCCCC, 10.0, 10.0, "root/label");
    let data = synthetic_pixels(None);
    let pixels = PixelBuffer {
        data: &data,
        width: 64,
        height: 64,
    };
    let mismatch = collect_element_colors(
        &scene,
        rect,
        &pixels,
        "root/label",
        std::slice::from_ref(&sprite),
    );
    assert!(mismatch.has_text);
    assert!(mismatch.foreground.is_none());
    assert_eq!(mismatch.background.as_deref(), Some("#FFFFFF"));
    assert!(mismatch.contrast.is_none());
    assert!(mismatch.contrast_pass.is_none());
    let violations = metrics::check_contrast(&[colored_box("root/label", "label", mismatch)]);
    assert_eq!(violations.len(), 1, "{violations:#?}");
    assert_eq!(violations[0].severity, "P1");

    // 无文本元素仅记录实际表面背景，文本对比度不适用且不得伪造主题前景色。
    let textless = collect_element_colors(&scene, rect, &pixels, "root/surface", &[]);
    assert!(!textless.has_text);
    assert!(textless.foreground.is_none());
    assert_eq!(textless.background.as_deref(), Some("#FFFFFF"));
    assert!(textless.contrast.is_none());
    assert!(textless.contrast_pass.is_none());
    assert!(metrics::check_contrast(&[colored_box("root/surface", "group", textless)]).is_empty());
}

#[test]
fn large_text_color_collection_uses_wcag_3_to_1_threshold() {
    let scene = synthetic_scene(0xFFFFFF);
    let rect = RectF {
        x: 0.0,
        y: 0.0,
        width: 64.0,
        height: 64.0,
    };
    // #949494 on #FFFFFF 约为 3.03:1：达到大字号 3:1，但低于正文 4.5:1。
    let label_sprite = synthetic_sprite(0x949494, 10.0, 10.0, "root/large-label");
    let data = synthetic_pixels(Some((12, 12, 0x949494)));
    let pixels = PixelBuffer {
        data: &data,
        width: 64,
        height: 64,
    };
    let large = collect_element_colors_with_threshold(
        &scene,
        rect,
        &pixels,
        "root/large-label",
        std::slice::from_ref(&label_sprite),
        metrics::LARGE_TEXT_CONTRAST_THRESHOLD,
    );
    assert_eq!(large.contrast_pass, Some(true));

    let body = collect_element_colors_with_threshold(
        &scene,
        rect,
        &pixels,
        "root/large-label",
        std::slice::from_ref(&label_sprite),
        metrics::CONTRAST_THRESHOLD,
    );
    assert_eq!(body.contrast_pass, Some(false));
}

#[test]
fn unwrapped_descendant_inherits_parent_descendant_clip() {
    let parent_clip = ClipBounds {
        x: 20.0,
        y: 30.0,
        width: 200.0,
        height: 80.0,
    };
    let observations = HashMap::from([(
        "root/parent".to_owned(),
        ElementObservation {
            descendant_clip_bounds: Some(parent_clip),
            ..Default::default()
        },
    )]);
    let inherited = effective_element_observation("root/parent/component/child", &observations);
    assert_eq!(inherited.clip_bounds, Some(parent_clip));
}

#[test]
fn low_contrast_dialog_label_collected_from_pixels_triggers_p1() {
    let scene = synthetic_scene(0xFFFFFF);
    let rect = RectF {
        x: 0.0,
        y: 0.0,
        width: 64.0,
        height: 64.0,
    };
    // 低对比文本 #CCCCCC on #FFFFFF，像素确实包含该字形颜色。
    let label_sprite = synthetic_sprite(0xCCCCCC, 10.0, 10.0, "root/dialog/label-account-kind");
    let data = synthetic_pixels(Some((12, 12, 0xCCCCCC)));
    let pixels = PixelBuffer {
        data: &data,
        width: 64,
        height: 64,
    };
    let colors = collect_element_colors(
        &scene,
        rect,
        &pixels,
        "root/dialog/label-account-kind",
        std::slice::from_ref(&label_sprite),
    );
    assert!(colors.has_text);
    assert_eq!(colors.foreground.as_deref(), Some("#CCCCCC"));
    assert_eq!(colors.background.as_deref(), Some("#FFFFFF"));
    assert_eq!(colors.contrast_pass, Some(false));

    let dialog = crate::ui::metrics::ElementBox {
        has_text: false,
        foreground: None,
        background: Some("#FFFFFF".to_owned()),
        ..colored_box(
            "root/dialog",
            "dialog",
            ElementColors {
                foreground: None,
                background: Some("#FFFFFF".to_owned()),
                contrast: None,
                contrast_pass: None,
                has_text: false,
                font_size: None,
                font_weight: None,
            },
        )
    };
    let label = colored_box("root/dialog/label-account-kind", "label", colors);
    let violations = metrics::check_contrast(&[dialog, label]);
    assert_eq!(violations.len(), 1, "{violations:#?}");
    assert_eq!(violations[0].severity, "P1");
    assert!(violations[0].message.contains("实际对比度"));
}

#[test]
fn rejects_invalid_size_and_page_selectors() {
    assert!(parse_sizes(None).is_ok());
    assert_eq!(
        parse_sizes(Some("960x760, 1280X800")).expect("valid sizes"),
        vec![(960.0, 760.0), (1280.0, 800.0)]
    );
    for invalid in ["", "bad", "960x760,bad", "0x760", "960x-1", "960x760,"] {
        assert!(
            parse_sizes(Some(invalid)).is_err(),
            "应拒绝尺寸 {invalid:?}"
        );
    }

    assert!(parse_scenarios(None).is_ok());
    assert_eq!(
        parse_scenarios(Some("market,account,market")).expect("valid pages"),
        vec!["market".to_owned(), "account".to_owned()]
    );
    for invalid in ["", "typo", "market,typo", "market,"] {
        assert!(
            parse_scenarios(Some(invalid)).is_err(),
            "应拒绝页面 {invalid:?}"
        );
    }
}
