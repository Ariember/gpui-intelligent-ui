# gpui-intelligent-ui

把模型返回的 OpenUI Lang 1.0 程序渲染成可交互的原生 GPUI 视图。适合在聊天消息里放一份可勾选的行程、一个能重算的报价单或一张可筛选的图表。解析、求值、控件与绘制都在 Rust 中完成，运行示例无需 Node.js、浏览器、API 密钥或模型服务。

实现对照 [Open Intelligent UI](https://github.com/thesysdev/open-intelligent-ui/tree/068982d3135664386641faab7f2c31feebb1969f) 的通用组件库及示例。包面向已有桌面宿主，模型调用、会话、工具权限与网络由宿主提供。上游 Next.js 站点及独立的特定场景应用不在包内。

![Windows 上的原生 GPUI 示例窗口](docs/gallery.png)

## 运行

在 Windows 上使用 Rust 1.100.1 和 MSVC 工具链。项目与同级 Kettu 桌面端对齐，使用 GPUI 0.3.0、gpui-component 1.2.0 和 gpui-kit-assets 1.2.0。

~~~powershell
cargo run --locked --features gallery --example gallery
cargo run --locked --features gallery --example gallery -- --program savings-cn --dark
cargo run --locked --features gallery --example gallery -- --file examples/programs/packing.oui
~~~

左侧切换 47 个原生示例。右上角可重置、切换主题、编辑源码并运行。试着拖动复利计算器的滑块，或者在旅行清单中添加、勾选、移除物品。示例只在点击复制时写入剪贴板，发送消息和打开链接都只展示预览。销售和工单看板使用内置演示数据。

用 `--program route --dark` 可以查看 [旧金山路线的实际窗口](docs/route.png)。这份示例用本地插画演示图片回填，底图来自 DataSF，每次切换分类或改变站点顺序时，`StreetNetwork` 都会按当前站点重新计算无向街道图上的最短路线。路线仅用于演示。[数据来源与授权](THIRD_PARTY.md) 随包提供。

## 接入 Kettu

在 `E:\code\Kettu\native\desktop\Cargo.toml` 已有的 `[dependencies]` 中加入一行。路径相对这个清单文件。

~~~toml
gpui-intelligent-ui = { path = "../../../gpui-intelligent-ui" }
~~~

沿用 Kettu 已有的 `gpui_component::init(cx)` 和窗口 `Root`。默认特性 `native` 不启动应用程序或创建新窗口。收到完整的 Markdown 代码块后，可以直接使用包内的 `AnswerBlock`。

~~~rust
use gpui::{App, Entity};
use gpui_intelligent_ui::{AnswerBlock, Language, State};

fn mount(info: &str, body: &str, saved: Option<State>, cx: &mut App)
    -> Option<Entity<AnswerBlock>>
{
    AnswerBlock::from_fence(info, body, saved, Language::Chinese, cx)
}
~~~

`AnswerBlock` 在后台解析和计算首帧，把 `Prepared` 送回前台挂载。它只处理 `openui`、`openui-lang`、`oui`，其它围栏返回 `None`。可继续使用 Kettu 的 `ui` 卡片、Mermaid 和普通代码块分支。需要自定义主题或启用图片、地图时，用 `from_fence_with` 在第一次绘制前配置视图。

**完整宿主示例见 [examples/kettu.rs](examples/kettu.rs)**。示例保留订阅、按字段筛选快照、将外部动作转发给上层，并对未授权的数据工具返回明确错误。`cargo run --locked --example kettu` 可单独检查示例程序的装载。

也可以在任何已有 GPUI 视图中直接挂载小型程序。

~~~rust
use gpui::{App, Entity, prelude::*};
use gpui_intelligent_ui::{IntelligentUi, Language, Result};

fn new_answer(cx: &mut App) -> Result<Entity<IntelligentUi>> {
    let ui = IntelligentUi::parse(r#"
root = Card([Title("周末出行"), Slider($n,1,8,1,"人数"), Text("预算 ¥" + $n * 120), Button("增加一人",@Set($n,@Min([8,$n+1])))])
$n = 2
"#)?;
    Ok(cx.new(|_| ui.with_language(Language::Chinese)))
}
~~~

把 `Entity<IntelligentUi>` 存在消息状态里，在 `render` 中调用 `div().w_full().min_w_0().child(answer.clone())`。每次渲染重新创建实体会丢失焦点和编辑状态。

1. 按会话、消息、块序号缓存实体，消息改写时丢弃旧实体。需要提前识别围栏时可调用 `is_openui_fence(info)`。
2. 订阅 `BlockEvent` 并保存 `Subscription`。`event.view` 是原始发送视图。直接嵌入 `IntelligentUi` 时订阅 `UiEvent` 即可。
3. 模型按需生成交互块时使用 `FENCED_PROMPT`。专门生成一份纯程序时使用 `SYSTEM_PROMPT`。两者共享 [组件和函数签名](src/prompt.txt)。未注册的宿主工具与网络媒体默认不写进提示词。

| 事件 | 宿主职责 |
| --- | --- |
| `Changed` | 从 `view.read(cx).runtime().state()` 取当前字段。按需保存允许持久化的键，避免记录敏感输入。恢复时在 `prepare()` 前调用 `Runtime::restore`。 |
| `Effect::ToAssistant` | 消息、上下文和经过校验的表单分别传递。可先填入输入框，等用户确认后发送。 |
| `Effect::OpenUrl` / `CopyToClipboard` | 已限制链接为不含用户名和密码的 HTTP(S)。沿用宿主的外链确认与剪贴板策略。 |
| `Query` | 在宿主校验工具白名单、权限与参数，异步调用后将原请求及结果传给 `view.update(cx, \|ui, cx\| ui.resolve(&query, result, cx))`。状态变化后过期请求会返回 `Error::StaleQuery`。手动接收事件时由宿主调度刷新，注册服务后由组件库调度。 |
| `Image` | 通过 `with_image_requests(true)` 显式启用。由宿主审核 URL 或搜索词，解码、缓存并用 `resolve_image` 回填 `Arc<gpui::Image>` 或面向用户的错误。 |
| `Map` | 通过 `with_map_requests(true)` 启用。按 `MapRequest.locations` 和 `route` 查找底图与路径，通过 `resolve_map` 回填 `Arc<MapData>`。坐标采用 GeoJSON 顺序 `[经度, 纬度]`。语言中的 `MapMarker` 按上游约定先写纬度、再写经度。 |
| `Error` | 展示解析、求值和校验错误。网络及工具错误应先脱敏，禁止回显原始凭据或完整后端响应。 |

图片和地图默认不发请求。每份可见文档最多产生 32 个不同的图片请求和 8 个不同的地图请求。地图路径总计不超过 60,000 个坐标点。可以只提供底图或只提供路线。异步回填时应保留原请求，视图移除后停止相关任务。参见 [图库的本地服务实现](examples/gallery/catalog.rs)。

## 原生服务

`Services` 按视图注册只读工具、图片和地图服务。已注册的类别由组件库在后台调度，同一请求不会同时发出事件。注册第一个工具后，所有未注册的工具都会明确报错。轮询从上一次成功返回时计时，失败时显示重试按钮，移除请求时取消任务。宿主可通过 `IntelligentUi::refresh` 主动重试。服务负责验证参数并提供脱敏错误。

~~~rust
use gpui_intelligent_ui::{IntelligentUi, Result, Services, Value};

fn catalog() -> Result<IntelligentUi> {
    let services = Services::default().query("inventory", |args| async move {
        match args["sku"].as_str() {
            Some("A1") => Ok(Value::from(12)),
            _ => Err("没有找到商品".to_owned()),
        }
    })?;
    let view = IntelligentUi::parse(r#"root=Text("库存 " + count)
count=Query("inventory", {sku:"A1"}, 0, 60)"#)?;
    Ok(view.with_services(services))
}
~~~

`Services::images` 接收图片加载函数。`image_assets` 还能用 `ImageAsset::source` 标出来源。`maps` 接收返回 `Arc<MapData>` 的函数，支持街道、公园、路线、署名和局部失败提示。用 `PromptOptions` 配置模型可用的 `image`、`search_image`、`map`、`youtube` 和 `.tool(...)`，再调用 `.fenced()` 或 `.standalone()`。提示词本身不授予访问权限。

### 可选联网功能

默认构建不启用联网。开启 `network` 后，使用 `Network::new` 设置应用的公开 User-Agent 和联系方式。只有显式配置的服务才会启用。调用 `network.install(services)` 将服务装入当前视图。启用前确认服务商的使用政策以及查询词、坐标的发送权限。

| 配置 | 用途 |
| --- | --- |
| `allow_image_host("upload.wikimedia.org")` | 允许精确域名的 HTTPS 图片，拒绝重定向。限制下载和解码尺寸，缓存近期图片。 |
| `wikimedia("zh")` | 用 [Wikipedia PageImages](https://www.mediawiki.org/wiki/API:Pageimages) 和 Commons 检索图片，展示来源链接。使用图片时核对原图许可。 |
| `osrm(base, "driving")` | 在宿主指定的 [OSRM](https://project-osrm.org/docs/v5.24.0/api/) 服务上按给定站点顺序获取路线。 |
| `overpass(endpoint)` | 用获准的 Overpass 接口拉取街道和绿地。保留 [OpenStreetMap 署名](https://www.openstreetmap.org/copyright)。 |

[联网示例](examples/providers.rs) 只查询固定的公开地标。设置 `OPENUI_PUBLIC_AGENT` 后可运行 `cargo run --locked --features network --example providers -- search`。其他模式为 `photo`、`route <OSRM 基础地址>` 和 `streets <Overpass 接口地址>`。

## 流式回复和无窗口执行

GPUI 中可以直接用 `AnswerBlock::streaming("openui", saved, Language::Chinese, cx)`。将新收到的片段依次送入 `block.update(cx, |b, cx| b.push(delta, cx))`，最后调用 `block.update(cx, |b, cx| b.finish(cx))`。预览和完整消息共用同一个视图。用 `streaming_with` 在首次渲染前配置服务。预览期间不触发外部动作和服务。解析失败会显示错误，宿主应处理返回的 `Result`。

`SavedAnswer::capture(scope, runtime, &["count"])` 仅序列化指定字段。通过 `SavedAnswer::decode(json, scope, &["count"])` 按当前白名单恢复。建议把会话、消息、版本和块序号组合成作用域。快照上限为 2 MiB。

只需要解释器时可在依赖中指定 `default-features = false`。传入 UTF-8 增量片段，`Stream` 缓存未完成的最后一行。`preview` 仅在有 `root` 后提供部分程序，`finish` 会检查尾行和代码围栏。预览不执行按钮动作或发出网络请求。不要把每次都包含历史内容的完整快照重复传给 `push`。

~~~rust
use gpui_intelligent_ui::{Result, Runtime, Stream};

fn receive(deltas: &[&str]) -> Result<Runtime> {
    let mut stream = Stream::default();
    let mut answer: Option<Runtime> = None;
    for delta in deltas {
        if stream.push(delta)? && let Some(program) = stream.preview() {
            if let Some(runtime) = &mut answer {
                runtime.update_program(program)?;
            } else {
                answer = Some(Runtime::new(program)?);
            }
        }
    }
    let complete = stream.finish()?;
    if let Some(mut runtime) = answer {
        runtime.update_program(complete)?;
        Ok(runtime)
    } else {
        Runtime::new(complete)
    }
}
~~~

需要展示流式预览时，在完整声明到达后把 `program` 交给现有 `IntelligentUi::update_program`，结束时再传入 `finish()` 的结果。复杂程序建议在后台合并增量，并控制送往界面的刷新频率。每条新回复使用独立的 `Runtime`。`state()` 使用不带 `$` 的键，`set` 可接受两种形式。

## 实现范围

- 识别上游通用库的 55 个组件名。列、行、盒子、响应式网格、卡片、滚动轮播、展开详情、Markdown、表格、表单、闪卡和计时器用 GPUI 构建。网格按消息容器的可用宽度换列。控件提供键盘焦点和中英文内置提示。
- 原生绘制柱状、折线、面积、饼图、环图、散点图和 SVG 图元。`with_palette` 可覆盖跟随宿主的默认主题，`with_motion(false)` 关闭庆祝动画。
- 支持 `$` 绑定、前向引用、条件表达式、`Query` 和五类动作。`@Each` 等 14 个内置函数及 59 个扩展函数覆盖列表、数值、文本、日期和数据汇总。`Action([...])` 按顺序在草稿中执行，出错时放弃本次修改与待发事件。
- `Map` 支持 Web Mercator 投影、拖动、缩放、复位、展开、分类和选点。未提供实际路径时明确标出直线示意。地图不提供导航指令。图表支持千分位、货币、百分比、悬浮查看和多系列开关。
- `Math` 使用 Rust 的 RaTeX 排版和绘制，包括根式、矩阵和积分。解析失败会显示诊断和原式。SVG 支持分组、旋转、变换和路径。可通过 `with_renderer` 定制原生节点。
- 所有构建均无 WebView。只保留 `HtmlView` 的输入兼容和不支持提示。YouTube 节点产生经过域名检查、保留起播时间的外链事件。
- 源码上限 512 KiB，单次渲染上限 4,096 个节点，单个集合最多 10,000 项。超限报错。无效函数参数按协议返回 `null`，并在文档的 `warnings` 中列出。宿主仍需控制输入来源、访问权限和持久化范围。

## 验证

~~~powershell
cargo test --locked --no-default-features
cargo test --locked --all-features --all-targets
cargo test --locked --doc
cargo clippy --locked --all-features --all-targets -- -D warnings
cargo fmt --all -- --check
cargo run --locked --features visual-tests --example gallery -- --capture target/preview.png --program lake --width 1120 --height 880
~~~

[上游样例集](tests/fixtures/upstream.json) 保留 44 份程序，其中两个网页样例只做协议兼容测试。图库展示另外 42 份上游程序和 [5 份中文示例](examples/programs)。`visual-tests` 用于调试构建下的输入、布局、点击和离屏截图。截图需要可用的图形设备。

采用 [MIT 许可证](LICENSE)。上游来源和授权声明见 [THIRD_PARTY.md](THIRD_PARTY.md)。
