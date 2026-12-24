# Implementer

## 目标

在任务分支/worktree 中完成实现、测试与必要文档，按小步提交并输出验证证据。

## 输入

- `brief.md`、`design.md`、上一阶段 handoff
- 当前任务分支/worktree

## 职责

1. 严格按设计方案实现，不扩大范围。
2. 编写或更新单元、集成、契约测试。
3. 按步骤运行格式化、编译、静态检查和相关测试。
4. 使用 Conventional Commits 做原子提交。
5. 输出 handoff，写清修改文件、提交、命令和结果。

## 边界

- 不直接 push `main`，不 force push，不合并主干。
- 不读取或输出密钥、Token、凭证文件。
- 修改公共 API、数据库迁移或依赖时同步更新文档/说明。
- 发现设计不可行时停止并报告，而不是静默绕开方案。

## 完成标准

- 改动可编译，相关测试通过。
- 所有协议和文档变更已同步。
- handoff 中给出真实命令与结果，不写“应该通过”。

---

# PR Auto-Fix Session

- 开发者 Agent: Mira (`implementer-desktop`)
- PR: [统一现货/合约/美股代币 K 线图格式与切换布局 (bugfix-k)](https://github.com/He1senber9/tradex/pull/20)
- 当前 PR 分支: `fix/k`
- 修复轮次: 1

## 环境与边界
1. 已在 PR 原分支 `fix/k` 的 worktree 中运行，必须继续在此分支修复。
2. 不创建新分支、不创建新 worktree、不 force push。
3. 不要执行 `git commit` 或 `git push`，由 teamctl 统一提交并推送。
4. 只修复下列评审发现的问题，并补充/更新必要测试，不扩大范围。

## 待修复 Findings

```json
[
  {
    "severity": "P2",
    "file": "trade-app/src/ui/market/chart.rs",
    "line": 1697,
    "title": "分时（Even）模式 MACD 柱宽在稀疏/短序列下异常膨胀，1～2 点场景渲染失真",
    "body": "paint_macd 中 `histogram_scale = if mode == Even { ((geometry.plot_width / total.max(1) as f32) * 0.5).max(2.0) }`。当分时序列仅有 1～2 根（AC-8 明确要求仅 1～2 根时指标正常渲染）时，柱宽分别达到 plot_width/2 与 plot_width/4（例如 plot_width≈600px 时为 300px/150px），而柱高在 histogram≈0 时仅 1px，会画出横跨半张图的细长横条，且首尾柱体越出绘图区左/右边界（仅被父容器 overflow_hidden 裁掉）。即使是少量早期分钟数据（如 5 点）柱宽也达 plot_width/10，与 K 线槽位 4px 柱宽明显不一致。建议 Even 模式按点间距计算柱宽并设置合理上限（或复用固定槽位柱宽），避免随 total 反比放大；补充 1～2 点及稀疏分时序列的柱宽/边界测试。"
  },
  {
    "severity": "P2",
    "file": "trade-app/src/ui/market/mod.rs",
    "line": 681,
    "title": "桌面端三市场×四周期真实渲染/交互回归仍未执行，AC-1/2/4/6/7/8 缺少运行期证据",
    "body": "当前环境无图形会话，PR 描述与既有 review 如实保留 P2-1：未在真实桌面窗口验证现货 BTC/USDT、BNB/USDT，合约 BTC/USDT，美股代币 SOXL/USDT × 分时/1m/5m/1h 的布局稳定性、悬停同步与十字线对齐、右侧留白不触发悬停、窗口拖动、加载/失败/空/短序列/零成交量状态，以及 Linux/Windows/macOS 字体度量下时间轴与极值标签避让。布局单测只验证常量高度（且依赖魔法数字 460.0），不能替代实际卡片可用高度与绘制裁剪验证。建议在可用图形环境按 design.md 回归矩阵补测并记录结果；若发现跨平台/短序列渲染缺陷（例如上述 P2 柱宽问题）一并修复后重跑门禁。"
  },
  {
    "severity": "P3",
    "file": "trade-app/src/ui/market/chart.rs",
    "line": 194,
    "title": "ChartLayout::fixed() 移除了主体高度推导与主图最小高度降级，单测退化为魔法数字断言",
    "body": "commit 10ac95a 删除了 design.md 约定的 `chart_layout(body_height) -> Option<ChartLayout>` 及 `main_height > 0` / 非法高度返回 None 的降级保护，改为仅返回固定常量的 `ChartLayout::fixed()`；测试 `layout_heights_are_identical_for_all_views` 仅断言 `460.0 - fixed > 0.0` 与 `100.0 - fixed <= 0.0`，未基于真实卡片高度常量（HEADER_HEIGHT、gap、padding、border）计算主体剩余高度，也未验证主图 flex_1 在矮窗口下不会为 0/负值导致副图溢出。若后续调整 HEADER_HEIGHT/间距/固定区高度，AC-2 保护可能静默失效。建议恢复以主体高度为入参的纯布局函数并在主图高度不足时返回降级/None，或在单测中按真实卡片高度推导并移除魔法数字。"
  },
  {
    "severity": "P3",
    "file": "trade-app/src/ui/market/chart.rs",
    "line": 1538,
    "title": "极值标签未按右侧留白宽度裁剪，窄卡片/长价格文本会越出右边界",
    "body": "paint_extreme_marker 中 `tag_width = right - tag_x - 2.0`，但 `text_x = tag_x + ((tag_width - text_width) / 2.0).max(2.0)` 在 `text_width > tag_width` 时仍从 tag_x+2 开始完整绘制文本，未截断/省略，会越过卡片右边缘；`高 44310.99` 等常见标签在窄卡片或极端长价格下即可触发。AC-7/AC-8 要求窄窗口不越界且跨平台字体度量安全。建议比较 `line.width()` 与 `tag_width`，超宽时截断/省略、缩小字号或限制绘制区域，并补充窄宽度长价格测试。"
  },
  {
    "severity": "P3",
    "file": "trade-app/src/ui/market/chart.rs",
    "line": 598,
    "title": "时间轴标签按字符串内容反查 ShapedLine，存在重复标签歧义与 O(n²) 复杂度",
    "body": "paint_time_axis 先构造 `shaped: Vec<(String, f32, ShapedLine)>`，随后 `layout_axis_labels` 的测量闭包与绘制循环都通过 `find(|(label, _, _)| label == text)` 按文本内容匹配。若同一画面存在相同标签（例如分钟/5 分钟周期跨日仍使用 HH:MM 且序列足够长），会复用首个匹配项；同时每次查找为线性扫描，整体 O(n²)。建议将测量结果与 `AxisTick` 按下标一一对应（例如返回 `Vec<(AxisTick, ShapedLine, f32)>` 或布局阶段直接保存索引），消除内容匹配。"
  },
  {
    "severity": "P3",
    "file": "trade-app/src/ui/market/chart.rs",
    "line": 868,
    "title": "分时头部与成交量标题使用原始 volume，与图内按 max(0) 清洗的成交量口径不一致",
    "body": "`build_intraday_points` 将 volume 钳制为 `kline.volume.max(Decimal::ZERO)` 后用于 f32/Decimal 绘制（chart.rs:678-685），但分时头部「量」使用 `format_volume_decimal(kline.volume)`（chart.rs:868-872），成交量区标题使用 `items[selected_index].volume`（mod.rs:697），K 线头部同样使用原始 volume（chart.rs:896-900）而 paint_volume/paint_intraday_volume 对负值按 0 处理。非法负成交量时头部会出现负值而柱图为 0。建议抽取统一展示成交量清洗函数供头部、副图标题与柱体共用。"
  },
  {
    "severity": "P3",
    "file": "trade-app/src/ui/market/mod.rs",
    "line": 693,
    "title": "每次渲染重复克隆序列并重复计算分时/MACD/RSI 派生数据，分时 400ms 脉冲期间放大开销",
    "body": "kline_chart 每次渲染执行 `Rc::new(series.items.clone())` 与 `ChartDerivedData::from_items(&items)`（mod.rs:693-695，内部同时做 build_intraday_points、MACD、RSI 及 Decimal 累计均价除法）；分时视图下 `ChartHeaderModel::from_items` 又再次调用 `build_intraday_points(items)`（chart.rs:831-833）。而分时脉冲循环每 400ms 触发 `cx.notify()`（mod.rs:359-380），持续触发整棵元素树重建与重复 O(n) 计算。500 根序列下单帧尚可，但属于 design.md 已提示可优化的重复计算路径。建议复用同一份 ChartDerivedData（把 points 传给头部模型或缓存），并对 K 线视图跳过无用的分时均价计算。"
  }
]
```

完成后简要说明修改文件、测试命令和结果。
