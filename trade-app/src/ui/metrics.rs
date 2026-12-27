//! UI 审美与布局指标（可机检部分）。
//!
//! 这些检查不依赖 GPUI 渲染，只处理配色 token 与元素几何，供无头快照
//! harness 与 `ui-aesthetic` 门禁调用。视觉审美（层级、留白节奏等）由产品
//! 经理按 `agent-team/config/ui-rubric.yaml` 结合截图人工/视觉模型评审。

use serde::{Deserialize, Serialize};

use super::theme::ThemePalette;

/// 可点击元素最小命中区（逻辑像素）。
pub(crate) const MIN_HIT_TARGET: f32 = 24.0;
/// 布局网格单位（逻辑像素，桌面端 4px 栅格）。
pub(crate) const GRID_UNIT: f32 = 4.0;
/// 网格对齐容差（逻辑像素）：允许居中偏移（如 34px 标题栏内 20px 按钮 y=6.5）。
pub(crate) const GRID_TOLERANCE: f32 = 1.5;
/// 几何边界容差（逻辑像素）：越界与父子包含判定容许的贴边误差。
pub(crate) const EDGE_TOLERANCE: f32 = 2.0;
/// 正文文本对比度阈值（WCAG AA）。
pub(crate) const CONTRAST_THRESHOLD: f32 = 4.5;
/// 大字号文本对比度阈值（WCAG AA）。
pub(crate) const LARGE_TEXT_CONTRAST_THRESHOLD: f32 = 3.0;
/// WCAG AA 大字号文本下限：18pt（24 CSS px），任意字重。
pub(crate) const LARGE_TEXT_MIN_FONT_SIZE: f32 = 24.0;
/// WCAG AA 粗体大字号文本下限：14pt（约 18.66 CSS px）。
pub(crate) const LARGE_BOLD_TEXT_MIN_FONT_SIZE: f32 = 18.66;
/// WCAG AA 大字号粗体下限：700。
pub(crate) const LARGE_TEXT_MIN_FONT_WEIGHT: f32 = 700.0;
/// 界面最小可读字号（逻辑像素），与 `theme::FONT_MIN` 一致。
pub(crate) const MIN_FONT_SIZE: f32 = 12.0;
/// 重叠判定容差（逻辑像素）：小于该值的交叉视为贴边而非重叠。
pub(crate) const OVERLAP_TOLERANCE: f32 = 4.0;
/// 标题栏 chrome 高度（gpui-component `TitleBar` 常量 34px）。
///
/// 网格检查以内容区原点为基准，标题栏本身作为组件库 chrome 豁免。
pub(crate) const TITLE_BAR_CHROME_HEIGHT: f32 = 34.0;

/// 元素在渲染时实际受到的祖先/滚动区域裁剪边界（逻辑像素）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(crate) struct ClipBounds {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

impl ClipBounds {
    /// 两个裁剪区域的交集；无交集时返回零尺寸矩形。
    pub(crate) fn intersect(self, other: Self) -> Self {
        let left = self.x.max(other.x);
        let top = self.y.max(other.y);
        let right = (self.x + self.width).min(other.x + other.width);
        let bottom = (self.y + self.height).min(other.y + other.height);
        Self {
            x: left,
            y: top,
            width: (right - left).max(0.0),
            height: (bottom - top).max(0.0),
        }
    }
}

/// 被观察元素在窗口坐标系中的几何信息。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct ElementBox {
    /// 元素路径（`ElementId` 拼接）。
    pub(crate) path: String,
    /// 归一化角色名（小写、无分隔符），缺失时为 `None`。
    pub(crate) role: Option<String>,
    /// 可访问标签。
    pub(crate) label: Option<String>,
    /// 窗口局部坐标下的左上角 x。
    pub(crate) x: f32,
    /// 窗口局部坐标下的左上角 y。
    pub(crate) y: f32,
    /// 宽度（逻辑像素）。
    pub(crate) width: f32,
    /// 高度（逻辑像素）。
    pub(crate) height: f32,
    /// 元素实际计算字号（逻辑像素）；未采集时为 `None`。
    #[serde(default)]
    pub(crate) font_size: Option<f32>,
    /// 元素实际计算字重（100–900）；未采集时为 `None`。
    #[serde(default)]
    pub(crate) font_weight: Option<f32>,
    /// 元素自身受到的祖先 content mask；未采集时为 `None`，仅按窗口边界检查。
    #[serde(default)]
    pub(crate) clip_bounds: Option<ClipBounds>,
    /// 元素是否可见。
    pub(crate) visible: bool,
    /// 元素是否禁用。
    pub(crate) disabled: bool,
    /// 元素实际渲染文本字形颜色（`#RRGGBB`）；无文本或未能校验时缺失。
    #[serde(default)]
    pub(crate) foreground: Option<String>,
    /// 元素实际渲染背景色（`#RRGGBB`，无文本元素记录中心表面背景）。
    #[serde(default)]
    pub(crate) background: Option<String>,
    /// 逐元素实际文本对比度（前景色/背景色）；无文本或未能校验时缺失。
    #[serde(default)]
    pub(crate) contrast: Option<f32>,
    /// 逐元素文本对比度是否达到 WCAG AA 正文阈值；无文本或未能校验时缺失。
    #[serde(default, rename = "pass")]
    pub(crate) contrast_pass: Option<bool>,
    /// 元素是否包含实际渲染的文本字形；`false` 表示文本对比度不适用。
    #[serde(default)]
    pub(crate) has_text: bool,
}

impl ElementBox {
    /// 元素是否为可交互控件（需要满足最小命中区）。
    pub(crate) fn interactive(&self) -> bool {
        matches!(
            self.role.as_deref(),
            Some(
                "button"
                    | "checkbox"
                    | "switch"
                    | "tab"
                    | "link"
                    | "combobox"
                    | "menuitem"
                    | "radiobutton"
                    | "slider"
            )
        )
    }

    /// 用于报错定位的可读描述。
    pub(crate) fn describe(&self) -> String {
        let role = self.role.as_deref().unwrap_or("unknown");
        let label = self.label.as_deref().unwrap_or("");
        format!(
            "{role} {label:?} @({:.1},{:.1} {:.1}x{:.1})",
            self.x, self.y, self.width, self.height
        )
    }
}

/// 一条指标违规。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Violation {
    /// 违规类别：`contrast` / `overflow` / `clipped` / `overlap` / `grid` / `hit_target`。
    pub(crate) kind: String,
    /// 严重级别：`P1`（阻断）或 `P2`（建议）。
    pub(crate) severity: String,
    /// 相关元素描述或 token 对名称。
    pub(crate) element: String,
    /// 人类可读说明（含具体数值）。
    pub(crate) message: String,
    /// 相关度量值（对比度比值、像素大小等）。
    pub(crate) value: f32,
}

/// sRGB 单通道（0-255）转线性光强。
pub(crate) fn srgb_channel_to_linear(channel: u8) -> f32 {
    let value = f32::from(channel) / 255.0;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// 相对亮度（WCAG 2.x）。
pub(crate) fn relative_luminance(rgb: u32) -> f32 {
    let r = srgb_channel_to_linear(((rgb >> 16) & 0xFF) as u8);
    let g = srgb_channel_to_linear(((rgb >> 8) & 0xFF) as u8);
    let b = srgb_channel_to_linear((rgb & 0xFF) as u8);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// 前景色与背景色的对比度（1.0 ~ 21.0）。
pub(crate) fn contrast_ratio(foreground: u32, background: u32) -> f32 {
    let lighter = relative_luminance(foreground).max(relative_luminance(background));
    let darker = relative_luminance(foreground).min(relative_luminance(background));
    (lighter + 0.05) / (darker + 0.05)
}

/// 解析 `#RRGGBB` 或 `RRGGBB` 形式的颜色。
pub(crate) fn parse_hex_color(value: &str) -> Option<u32> {
    let hex = value.strip_prefix('#').unwrap_or(value);
    if hex.len() != 6 {
        return None;
    }
    u32::from_str_radix(hex, 16).ok()
}

/// 对比度是否达到正文 WCAG AA 阈值。
pub(crate) fn contrast_passes(ratio: f32) -> bool {
    contrast_passes_with_threshold(ratio, CONTRAST_THRESHOLD)
}

/// 对比度是否达到指定 WCAG AA 阈值。
pub(crate) fn contrast_passes_with_threshold(ratio: f32, threshold: f32) -> bool {
    ratio + f32::EPSILON >= threshold
}

/// 根据实际字号/字重判断是否属于 WCAG AA 大字号文本。
pub(crate) fn is_large_text(font_size: Option<f32>, font_weight: Option<f32>) -> bool {
    let Some(font_size) = font_size else {
        return false;
    };
    let regular_large = font_size + f32::EPSILON >= LARGE_TEXT_MIN_FONT_SIZE;
    let bold_large = font_size + f32::EPSILON >= LARGE_BOLD_TEXT_MIN_FONT_SIZE
        && font_weight.unwrap_or(400.0) + f32::EPSILON >= LARGE_TEXT_MIN_FONT_WEIGHT;
    regular_large || bold_large
}

/// 元素应使用的 WCAG AA 对比度阈值：大字号 3:1，正文 4.5:1。
pub(crate) fn contrast_threshold(font_size: Option<f32>, font_weight: Option<f32>) -> f32 {
    if is_large_text(font_size, font_weight) {
        LARGE_TEXT_CONTRAST_THRESHOLD
    } else {
        CONTRAST_THRESHOLD
    }
}

/// 检查主题配色表中所有文本/背景 token 对是否满足对比度阈值。
pub(crate) fn check_token_contrast(palette: &ThemePalette) -> Vec<Violation> {
    palette
        .contrast_pairs()
        .into_iter()
        .filter_map(|(pair, foreground, background)| {
            let ratio = contrast_ratio(foreground, background);
            (ratio + f32::EPSILON < CONTRAST_THRESHOLD).then(|| Violation {
                kind: "contrast".to_owned(),
                severity: "P1".to_owned(),
                element: format!("{}: {pair}", palette.name),
                message: format!(
                    "{pair} 对比度 {ratio:.2}:1 低于 WCAG AA 阈值 {CONTRAST_THRESHOLD:.1}:1（#{foreground:06X} on #{background:06X}）"
                ),
                value: ratio,
            })
        })
        .collect()
}

/// 基于 manifest 元素实际渲染色检查逐元素文本对比度。
///
/// 每个可见元素必须带有实际采集到的前景/背景色；缺失视为不可验证的 P1 违规，
/// 而不是静默跳过。比值按元素实际颜色重新计算，不信任静态 token 表。
pub(crate) fn check_contrast(elements: &[ElementBox]) -> Vec<Violation> {
    let mut violations = Vec::new();
    // 模态弹窗打开时，仅校验弹窗层（遮罩及其子树）；被遮罩覆盖的背景元素不可交互，
    // 不纳入正文对比度要求。禁用控件按 WCAG 1.4.3 豁免。
    let modal_path = elements
        .iter()
        .find(|element| element.visible && element.role.as_deref() == Some("dialog"))
        .map(|element| element.path.as_str());
    let in_active_layer = |element: &ElementBox| {
        let Some(modal) = modal_path else {
            return true;
        };
        element.path == modal
            || element
                .path
                .strip_prefix(modal)
                .is_some_and(|rest| rest.starts_with('/'))
    };
    for element in elements
        .iter()
        .filter(|element| element.visible && !element.disabled && in_active_layer(element))
    {
        // 无文本元素只记录实际表面背景，文本对比度不适用，不伪造前景色。
        if !element.has_text {
            continue;
        }
        let (Some(foreground), Some(background)) = (
            element.foreground.as_deref().and_then(parse_hex_color),
            element.background.as_deref().and_then(parse_hex_color),
        ) else {
            violations.push(Violation {
                kind: "contrast".to_owned(),
                severity: "P1".to_owned(),
                element: element.describe(),
                message: format!(
                    "元素包含文本但缺少通过截图像素校验的实际渲染前景/背景色，无法验证对比度：{}",
                    element.describe()
                ),
                value: 0.0,
            });
            continue;
        };
        let ratio = contrast_ratio(foreground, background);
        let threshold = contrast_threshold(element.font_size, element.font_weight);
        if !contrast_passes_with_threshold(ratio, threshold) {
            violations.push(Violation {
                kind: "contrast".to_owned(),
                severity: "P1".to_owned(),
                element: element.describe(),
                message: format!(
                    "{} 实际对比度 {ratio:.2}:1 低于 WCAG AA 阈值 {threshold:.1}:1（#{foreground:06X} on #{background:06X}）",
                    element.describe(),
                ),
                value: ratio,
            });
        }
    }
    violations
}

/// 检查元素是否越出窗口边界（右侧/底部溢出）或落在窗口外。
pub(crate) fn check_overflow(elements: &[ElementBox], width: f32, height: f32) -> Vec<Violation> {
    let mut violations = Vec::new();
    for element in elements.iter().filter(|element| element.visible) {
        let right = element.x + element.width;
        let bottom = element.y + element.height;
        if element.x < -EDGE_TOLERANCE
            || element.y < -EDGE_TOLERANCE
            || right > width + EDGE_TOLERANCE
            || bottom > height + EDGE_TOLERANCE
        {
            violations.push(Violation {
                kind: "overflow".to_owned(),
                severity: "P1".to_owned(),
                element: element.describe(),
                message: format!(
                    "元素越出窗口边界 {width:.0}x{height:.0}：{}",
                    element.describe()
                ),
                value: (right - width).max(bottom - height).max(0.0),
            });
        }
        if element.width <= 0.0 || element.height <= 0.0 {
            violations.push(Violation {
                kind: "clipped".to_owned(),
                severity: "P1".to_owned(),
                element: element.describe(),
                message: format!("可见元素被裁剪为零尺寸：{}", element.describe()),
                value: element.width.min(element.height),
            });
        }
        if let Some(clip) = element.clip_bounds {
            let clip_is_window = clip.x.abs() <= EDGE_TOLERANCE
                && clip.y.abs() <= EDGE_TOLERANCE
                && (clip.width - width).abs() <= EDGE_TOLERANCE
                && (clip.height - height).abs() <= EDGE_TOLERANCE;
            if !clip_is_window
                && (element.x < clip.x - EDGE_TOLERANCE
                    || element.y < clip.y - EDGE_TOLERANCE
                    || right > clip.x + clip.width + EDGE_TOLERANCE
                    || bottom > clip.y + clip.height + EDGE_TOLERANCE)
            {
                let clipped_x = (clip.x - element.x)
                    .max(right - (clip.x + clip.width))
                    .max(0.0);
                let clipped_y = (clip.y - element.y)
                    .max(bottom - (clip.y + clip.height))
                    .max(0.0);
                violations.push(Violation {
                    kind: "clipped".to_owned(),
                    severity: "P1".to_owned(),
                    element: element.describe(),
                    message: format!(
                        "可见元素被祖先/滚动区域裁剪：{}（内容区域 ({:.1},{:.1} {:.1}x{:.1})）",
                        element.describe(),
                        clip.x,
                        clip.y,
                        clip.width,
                        clip.height
                    ),
                    value: clipped_x.max(clipped_y),
                });
            }
        }
    }
    violations
}

/// 检查可交互元素的最小命中区（≥ 24×24 逻辑像素）。
///
/// 采用 WCAG 2.2 AA 2.5.8 的“间距例外”：紧凑控件（如 20px 高的标签按钮）若以自身
/// 中心为中心的 24×24 命中区不与任何其他可交互元素相交，则视为满足最小目标尺寸；
/// 命中区过小且与相邻控件拥挤时判为 P1 违规。
pub(crate) fn check_hit_targets(elements: &[ElementBox]) -> Vec<Violation> {
    let interactive: Vec<&ElementBox> = elements
        .iter()
        .filter(|element| element.visible && element.interactive() && !element.disabled)
        .collect();
    let mut violations = Vec::new();
    for element in &interactive {
        let smallest = element.width.min(element.height);
        if smallest + f32::EPSILON >= MIN_HIT_TARGET {
            continue;
        }
        let center_x = element.x + element.width / 2.0;
        let center_y = element.y + element.height / 2.0;
        let half = MIN_HIT_TARGET / 2.0;
        let (left, right) = (center_x - half, center_x + half);
        let (top, bottom) = (center_y - half, center_y + half);
        let crowded = interactive.iter().any(|other| {
            if std::ptr::eq(*other, *element) {
                return false;
            }
            let overlap_x = right.min(other.x + other.width) - left.max(other.x);
            let overlap_y = bottom.min(other.y + other.height) - top.max(other.y);
            overlap_x > 0.0 && overlap_y > 0.0
        });
        if crowded {
            violations.push(Violation {
                kind: "hit_target".to_owned(),
                severity: "P1".to_owned(),
                element: element.describe(),
                message: format!(
                    "可交互元素 {:.1}x{:.1} 小于 {MIN_HIT_TARGET:.0}x{MIN_HIT_TARGET:.0} 且 24px 命中区与相邻控件相交：{}",
                    element.width,
                    element.height,
                    element.describe()
                ),
                value: smallest,
            });
        }
    }
    violations
}

/// 检查元素位置是否落在 4px 网格（容差 [`GRID_TOLERANCE`]）。
///
/// 规则：
/// - 标题栏（组件库 34px chrome）豁免；
/// - 纵坐标以内容区原点（[`TITLE_BAR_CHROME_HEIGHT`]）为基准，避免标题栏高度级联放大误差；
/// - 只约束位置（x、y），内容自适应控件的宽高由文本度量决定，不做网格要求；
/// - 组件内部文本字段/开关（`textinput`/`passwordinput`/`switch`）含组件内边距，不参与约束。
pub(crate) fn check_grid(elements: &[ElementBox], content_origin_y: f32) -> Vec<Violation> {
    let mut violations = Vec::new();
    for element in elements.iter().filter(|element| element.visible) {
        let bottom = element.y + element.height;
        if bottom <= content_origin_y + EDGE_TOLERANCE {
            continue;
        }
        // 组件内部输入/开关的 a11y 边界含组件内边距（如 Input 的 1px 边框 + 8px 内边距），
        // 外层容器已按网格摆放，内部文本字段不参与网格约束。
        if matches!(
            element.role.as_deref(),
            Some("textinput" | "passwordinput" | "switch")
        ) {
            continue;
        }
        let relative_y = element.y - content_origin_y;
        for (name, value) in [("x", element.x), ("y", relative_y)] {
            let nearest = (value / GRID_UNIT).round() * GRID_UNIT;
            if (value - nearest).abs() > GRID_TOLERANCE {
                violations.push(Violation {
                    kind: "grid".to_owned(),
                    severity: "P2".to_owned(),
                    element: element.describe(),
                    message: format!(
                        "{name}={value:.1} 偏离 {GRID_UNIT:.0}px 网格（最近网格线 {nearest:.0}）：{}",
                        element.describe()
                    ),
                    value: (value - nearest).abs(),
                });
            }
        }
    }
    violations
}

/// 检查同层元素之间的重叠（忽略父子包含关系）。
pub(crate) fn check_overlap(elements: &[ElementBox]) -> Vec<Violation> {
    let mut violations = Vec::new();
    let visible: Vec<&ElementBox> = elements.iter().filter(|element| element.visible).collect();
    // 模态弹窗打开时，遮罩后的背景元素与弹窗内元素分属不同层，跨层重叠属预期行为。
    let modal = visible
        .iter()
        .copied()
        .find(|element| element.role.as_deref() == Some("dialog"));
    // 以可访问元素路径区分层级：路径以弹窗元素路径为前缀的元素属于弹窗内部。
    let in_modal = |element: &ElementBox| -> bool {
        modal.is_some_and(|modal| element.path.starts_with(&modal.path))
    };
    for (index, first) in visible.iter().enumerate() {
        for second in visible.iter().skip(index + 1) {
            if in_modal(first) != in_modal(second) {
                continue;
            }
            if first.path.starts_with(&second.path) || second.path.starts_with(&first.path) {
                continue;
            }
            if self::contains(first, second) || self::contains(second, first) {
                continue;
            }
            let overlap_x =
                (first.x + first.width).min(second.x + second.width) - first.x.max(second.x);
            let overlap_y =
                (first.y + first.height).min(second.y + second.height) - first.y.max(second.y);
            if overlap_x > OVERLAP_TOLERANCE && overlap_y > OVERLAP_TOLERANCE {
                violations.push(Violation {
                    kind: "overlap".to_owned(),
                    severity: "P1".to_owned(),
                    element: format!("{} <-> {}", first.describe(), second.describe()),
                    message: format!(
                        "元素重叠 {overlap_x:.1}x{overlap_y:.1}：{} 与 {}",
                        first.describe(),
                        second.describe()
                    ),
                    value: overlap_x.min(overlap_y),
                });
            }
        }
    }
    violations
}

/// `outer` 是否完全包含 `inner`。
fn contains(outer: &ElementBox, inner: &ElementBox) -> bool {
    inner.x >= outer.x - EDGE_TOLERANCE
        && inner.y >= outer.y - EDGE_TOLERANCE
        && inner.x + inner.width <= outer.x + outer.width + EDGE_TOLERANCE
        && inner.y + inner.height <= outer.y + outer.height + EDGE_TOLERANCE
}

/// 汇总一次快照的全部几何违规（网格为 P2 提示，其余 P1 阻断）。
pub(crate) fn check_elements(elements: &[ElementBox], width: f32, height: f32) -> Vec<Violation> {
    let mut violations = check_overflow(elements, width, height);
    violations.extend(check_hit_targets(elements));
    violations.extend(check_overlap(elements));
    violations.extend(check_grid(elements, TITLE_BAR_CHROME_HEIGHT));
    violations
}

/// 快照是否无阻断违规（P1）。
pub(crate) fn blocking(violations: &[Violation]) -> bool {
    violations
        .iter()
        .any(|violation| violation.severity == "P1")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::{DARK, LIGHT};

    fn element(role: &str, x: f32, y: f32, width: f32, height: f32) -> ElementBox {
        ElementBox {
            path: format!("root/{role}-{x}-{y}"),
            role: Some(role.to_owned()),
            label: Some(String::new()),
            x,
            y,
            width,
            height,
            font_size: None,
            font_weight: None,
            clip_bounds: None,
            visible: true,
            disabled: false,
            foreground: None,
            background: None,
            contrast: None,
            contrast_pass: None,
            has_text: true,
        }
    }

    #[test]
    fn contrast_ratio_matches_wcag_reference() {
        assert!((contrast_ratio(0x000000, 0xFFFFFF) - 21.0).abs() < 0.01);
        assert!((contrast_ratio(0xFFFFFF, 0xFFFFFF) - 1.0).abs() < 0.01);
        assert!((contrast_ratio(0x777777, 0xFFFFFF) - 4.48).abs() < 0.05);
    }

    #[test]
    fn both_themes_pass_wcag_aa_on_every_token_pair() {
        for palette in [&DARK, &LIGHT] {
            let violations = check_token_contrast(palette);
            assert!(
                violations.is_empty(),
                "theme {} contrast violations: {violations:#?}",
                palette.name
            );
        }
    }

    #[test]
    fn light_and_dark_palettes_share_the_same_token_names() {
        // 两份配色表由同一结构体承载，字段完整即无遗漏；此处校验关键语义 token 非零。
        for palette in [&DARK, &LIGHT] {
            assert_ne!(palette.background, 0);
            assert_ne!(palette.foreground, 0);
            assert_ne!(palette.primary, 0);
            assert_ne!(palette.bullish, 0);
            assert_ne!(palette.bearish, 0);
            assert_ne!(palette.muted_foreground, 0);
            assert_eq!(
                palette.name,
                if palette.mode == gpui_kit::component::ThemeMode::Light {
                    "light"
                } else {
                    "dark"
                }
            );
        }
        assert_ne!(DARK.background, LIGHT.background);
        assert_ne!(DARK.foreground, LIGHT.foreground);
        assert_ne!(DARK.overlay, LIGHT.overlay);
        assert_eq!(DARK.overlay & 0xFF, 0x66);
        assert_eq!(LIGHT.overlay & 0xFF, 0x66);
    }

    #[test]
    fn detects_overflow_clipping_hit_target_and_overlap() {
        let elements = vec![
            element("button", 900.0, 10.0, 80.0, 32.0),
            element("button", 10.0, 10.0, 16.0, 16.0),
            element("button", 28.0, 10.0, 32.0, 32.0),
            element("button", 100.0, 100.0, 40.0, 32.0),
            element("button", 120.0, 110.0, 40.0, 32.0),
            ElementBox {
                path: "root/zero".to_owned(),
                role: Some("button".to_owned()),
                label: None,
                x: 10.0,
                y: 60.0,
                width: 0.0,
                height: 24.0,
                font_size: None,
                font_weight: None,
                clip_bounds: None,
                visible: true,
                disabled: false,
                foreground: None,
                background: None,
                contrast: None,
                contrast_pass: None,
                has_text: true,
            },
        ];
        let violations = check_overflow(&elements, 960.0, 760.0);
        assert!(
            violations
                .iter()
                .any(|violation| violation.kind == "overflow")
        );
        assert!(
            violations
                .iter()
                .any(|violation| violation.kind == "clipped")
        );

        let hit = check_hit_targets(&elements);
        assert_eq!(hit.len(), 1, "only crowded 16x16 button violates: {hit:#?}");

        let overlap = check_overlap(&elements);
        assert_eq!(overlap.len(), 1, "only overlapping pair: {overlap:#?}");
    }

    #[test]
    fn detects_child_clipped_by_parent_content_mask_inside_window() {
        let parent = element("group", 120.0, 120.0, 200.0, 60.0);
        let mut child = element("link", 260.0, 130.0, 120.0, 32.0);
        child.path = "root/parent/child".to_owned();
        child.clip_bounds = Some(ClipBounds {
            x: 120.0,
            y: 120.0,
            width: 200.0,
            height: 60.0,
        });
        let mut contained = element("button", 140.0, 130.0, 160.0, 32.0);
        contained.path = "root/parent/contained".to_owned();
        contained.clip_bounds = child.clip_bounds;

        let violations = check_overflow(&[parent, child, contained], 960.0, 760.0);
        assert_eq!(violations.len(), 1, "{violations:#?}");
        assert_eq!(violations[0].kind, "clipped");
        assert_eq!(violations[0].severity, "P1");
        assert!(violations[0].message.contains("祖先/滚动区域"));
        assert!((violations[0].value - 60.0).abs() < 0.01);
    }

    #[test]
    fn compact_controls_pass_with_wcag_spacing_exception() {
        // 20px 高的紧凑标签按钮：24px 命中区互不相交时允许，符合 WCAG 2.2 AA 2.5.8 间距例外。
        let compact = vec![
            element("button", 425.0, 148.0, 32.0, 20.0),
            element("button", 459.0, 148.0, 27.0, 20.0),
            element("button", 488.0, 148.0, 27.0, 20.0),
        ];
        assert!(check_hit_targets(&compact).is_empty());
        // 同样尺寸但间距不足以容纳 24px 命中区时判为拥挤。
        let crowded = vec![
            element("button", 100.0, 10.0, 20.0, 20.0),
            element("button", 120.0, 10.0, 20.0, 20.0),
        ];
        assert_eq!(check_hit_targets(&crowded).len(), 2);
    }

    #[test]
    fn ignores_parent_child_containment_and_accepts_grid_tolerance() {
        let mut parent = element("button", 0.0, 0.0, 160.0, 48.0);
        parent.path = "root/parent".to_owned();
        let mut child = element("button", 8.0, 8.0, 32.0, 32.0);
        child.path = "root/parent/child".to_owned();
        assert!(check_overlap(&[parent.clone(), child.clone()]).is_empty());

        // 标题栏 chrome（34px）内元素豁免：窗口控制按钮居中偏移不报错。
        let chrome = element("button", 844.0, 6.5, 36.0, 20.0);
        assert!(check_grid(&[chrome], 34.0).is_empty());
        // 内容区 y 以标题栏底部为基准：(50-34)=16 对齐网格，不报错。
        let aligned = element("button", 216.0, 50.0, 48.0, 32.0);
        assert!(check_grid(&[aligned], 34.0).is_empty());
        // 明显偏离网格（x=6，距最近网格线 2px）应报 P2；宽度不参与网格检查。
        let off_grid = element("button", 6.0, 50.0, 27.0, 24.0);
        let violations = check_grid(&[off_grid], 34.0);
        assert_eq!(violations.len(), 1);
        assert!(violations[0].message.contains("x=6.0"));
    }

    #[test]
    fn no_font_size_below_minimum_in_app_sources() {
        // 字号下限守护：界面源码中不得出现小于 12px 的字号声明。
        fn walk(dir: &std::path::Path, offenders: &mut Vec<String>) {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, offenders);
                    continue;
                }
                if path.extension().and_then(|value| value.to_str()) != Some("rs") {
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                for (index, line) in text.lines().enumerate() {
                    for marker in ["font_size = px(", "text_size(px("] {
                        let Some(start) = line.find(marker) else {
                            continue;
                        };
                        let rest = &line[start + marker.len()..];
                        let number: String = rest
                            .chars()
                            .take_while(|ch| ch.is_ascii_digit() || *ch == '.')
                            .collect();
                        if let Ok(value) = number.parse::<f32>()
                            && value + f32::EPSILON < MIN_FONT_SIZE
                        {
                            offenders.push(format!(
                                "{}:{} {marker}{number})",
                                path.display(),
                                index + 1
                            ));
                        }
                    }
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut offenders = Vec::new();
        walk(&root, &mut offenders);
        assert!(
            offenders.is_empty(),
            "发现小于 {MIN_FONT_SIZE}px 的字号声明：{offenders:#?}"
        );
    }

    #[test]
    fn check_contrast_uses_actual_element_colors() {
        let mut low = element("label", 10.0, 10.0, 80.0, 20.0);
        low.foreground = Some("#777777".to_owned());
        low.background = Some("#FFFFFF".to_owned());
        low.contrast = Some(contrast_ratio(0x777777, 0xFFFFFF));
        low.contrast_pass = Some(false);
        let violations = check_contrast(&[low]);
        assert_eq!(violations.len(), 1);
        assert!(violations[0].message.contains("实际对比度"));

        let mut high = element("label", 10.0, 10.0, 80.0, 20.0);
        high.foreground = Some("#000000".to_owned());
        high.background = Some("#FFFFFF".to_owned());
        assert!(check_contrast(&[high]).is_empty());

        // 静态主题 token 全部通过也不能掩盖元素实际颜色缺失。
        let missing = element("label", 10.0, 10.0, 80.0, 20.0);
        let violations = check_contrast(&[missing]);
        assert_eq!(violations.len(), 1);
        assert!(
            violations[0]
                .message
                .contains("缺少通过截图像素校验的实际渲染前景/背景色")
        );
    }

    #[test]
    fn contrast_threshold_uses_large_text_wcag_aa_boundaries() {
        let mut body = element("label", 10.0, 10.0, 80.0, 20.0);
        body.font_size = Some(16.0);
        body.font_weight = Some(400.0);
        body.foreground = Some("#777777".to_owned());
        body.background = Some("#FFFFFF".to_owned());
        let body_violations = check_contrast(std::slice::from_ref(&body));
        assert_eq!(body_violations.len(), 1, "{body_violations:#?}");
        assert!(body_violations[0].message.contains("4.5:1"));

        // WCAG AA：18pt（24px）任意字重的大字号文本阈值为 3:1。
        let mut regular_large = body.clone();
        regular_large.font_size = Some(24.0);
        regular_large.foreground = Some("#949494".to_owned());
        assert!(check_contrast(std::slice::from_ref(&regular_large)).is_empty());

        // 14pt（约 18.66px）粗体同样属于大字号。
        let mut bold_large = regular_large.clone();
        bold_large.font_size = Some(18.66);
        bold_large.font_weight = Some(700.0);
        assert!(check_contrast(std::slice::from_ref(&bold_large)).is_empty());

        // 略低于大字号边界时仍按正文 4.5:1 判定。
        let mut regular_too_small = regular_large.clone();
        regular_too_small.font_size = Some(23.99);
        regular_too_small.font_weight = Some(600.0);
        assert_eq!(check_contrast(&[regular_too_small.clone()]).len(), 1);
        assert!(
            check_contrast(&[regular_too_small])[0]
                .message
                .contains("4.5:1")
        );

        let mut bold_too_small = bold_large.clone();
        bold_too_small.font_size = Some(18.65);
        assert_eq!(check_contrast(&[bold_too_small]).len(), 1);

        // 即使大字号也必须达到 3:1；2.995:1 仍应阻断。
        let mut large_failure = regular_large;
        large_failure.foreground = Some("#959595".to_owned());
        let violations = check_contrast(&[large_failure]);
        assert_eq!(violations.len(), 1, "{violations:#?}");
        assert!(violations[0].message.contains("3.0:1"));
    }

    #[test]
    fn textless_elements_record_surface_background_without_fake_foreground() {
        // 无文本控件只记录实际表面背景，文本对比度不适用，不因缺少前景色报 P1。
        let mut surface = element("group", 10.0, 10.0, 80.0, 20.0);
        surface.has_text = false;
        surface.foreground = None;
        surface.background = Some("#FFFFFF".to_owned());
        surface.contrast = None;
        surface.contrast_pass = None;
        assert!(check_contrast(&[surface]).is_empty());

        // 存在文本候选但截图像素校验未命中：不得伪造颜色，必须报 P1 缺失。
        let mut unverified = element("label", 10.0, 10.0, 80.0, 20.0);
        unverified.has_text = true;
        unverified.foreground = None;
        unverified.background = Some("#FFFFFF".to_owned());
        let violations = check_contrast(&[unverified]);
        assert_eq!(violations.len(), 1);
        assert_eq!(violations[0].severity, "P1");
    }

    #[test]
    fn low_contrast_dialog_label_triggers_p1() {
        let mut dialog = element("dialog", 0.0, 0.0, 960.0, 760.0);
        dialog.path = "root/dialog".to_owned();
        dialog.has_text = false;
        dialog.background = Some("#FFFFFF".to_owned());

        let mut label = element("label", 300.0, 200.0, 120.0, 20.0);
        label.path = "root/dialog/label-account-kind".to_owned();
        label.foreground = Some("#BBBBBB".to_owned());
        label.background = Some("#FFFFFF".to_owned());
        label.has_text = true;

        let violations = check_contrast(&[dialog, label]);
        assert_eq!(violations.len(), 1, "{violations:#?}");
        assert_eq!(violations[0].severity, "P1");
        assert!(violations[0].message.contains("#BBBBBB"));
    }

    #[test]
    fn no_hardcoded_color_literals_in_app_sources() {
        let needles = [
            concat!("rg", "b(0x"),
            concat!("rgb", "a(0x"),
            concat!("hs", "la(0x"),
            concat!("hs", "b(0x"),
        ];
        fn walk(dir: &std::path::Path, needles: &[&str], offenders: &mut Vec<String>) {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, needles, offenders);
                    continue;
                }
                if path.extension().and_then(|value| value.to_str()) != Some("rs") {
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                for (index, line) in text.lines().enumerate() {
                    if needles.iter().any(|needle| line.contains(needle)) {
                        offenders.push(format!("{}:{} {}", path.display(), index + 1, line.trim()));
                    }
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut offenders = Vec::new();
        walk(&root, &needles, &mut offenders);
        assert!(
            offenders.is_empty(),
            "发现硬编码颜色字面量（应改用 ui/theme.rs 语义 token）：{offenders:#?}"
        );
    }

    #[test]
    fn check_contrast_exempts_disabled_and_modal_background_layers() {
        let mut disabled = element("button", 10.0, 10.0, 80.0, 24.0);
        disabled.disabled = true;
        disabled.foreground = Some("#777777".to_owned());
        disabled.background = Some("#FFFFFF".to_owned());
        assert!(check_contrast(&[disabled]).is_empty());

        let mut modal = element("dialog", 0.0, 0.0, 960.0, 760.0);
        modal.path = "root/dialog".to_owned();
        modal.foreground = Some("#000000".to_owned());
        modal.background = Some("#FFFFFF".to_owned());

        let mut behind = element("button", 10.0, 10.0, 80.0, 24.0);
        behind.path = "root/sidebar/button".to_owned();
        behind.foreground = Some("#777777".to_owned());
        behind.background = Some("#FFFFFF".to_owned());

        let mut inside = element("button", 10.0, 10.0, 80.0, 24.0);
        inside.path = "root/dialog/button".to_owned();
        inside.foreground = Some("#777777".to_owned());
        inside.background = Some("#FFFFFF".to_owned());

        let violations = check_contrast(&[modal, behind, inside]);
        assert_eq!(violations.len(), 1, "{violations:#?}");
        assert!(violations[0].message.contains("#777777"));
    }

    #[test]
    fn disabled_or_invisible_elements_do_not_block_gate() {
        let mut hidden = element("button", 10.0, 10.0, 12.0, 12.0);
        hidden.visible = false;
        let mut disabled = element("button", 10.0, 10.0, 12.0, 12.0);
        disabled.disabled = true;
        assert!(check_hit_targets(&[hidden, disabled]).is_empty());
    }
}
