# Apipost Helper for OpenIDEA

仿 IntelliJ **Apipost-Helper 2.0** 的 OpenIDEA 插件：扫描 Spring Controller，
在侧栏形成「包 › Controller › 接口」树，双击跳源码，右键生成内置 HTTP Client
请求或同步到 Apipost 云端。

插件 API 1.22（OpenIDEA 0.1.59），构建产物为 `dist/plugin.wasm`。

## 功能

| 功能 | 入口 |
| --- | --- |
| 自动接口树 | 右侧工具窗口 **Apipost › 自动 APIs**，类级与方法级多路径取笛卡尔积 |
| 手动接口树 | **Apipost › 手动 APIs**：新建接口/目录、重命名、删除、调试、上传、拉取 |
| 树内搜索 | 支持接口名称与地址联动的顺序模糊搜索，忽略英文字母大小写 |
| Search Everywhere | 「Apipost」分类列出已扫描接口，按名称和地址搜索、跳转源码；输入 `操作:` 后再搜索接口可打开其操作菜单 |
| 刷新扫描 | 树工具栏「刷新」/ `Apipost: 刷新接口树` |
| 跳到源码 | 双击接口行，或右键「跳到源码」 |
| 生成 `.http` | 树工具栏「生成 .http」，或右键接口/类/包 |
| 上传到 Apipost | 树工具栏「全部上传」，或右键接口/类/包 |
| 上传当前文件 | 编辑器右键 `Apipost: 上传当前文件的接口` |
| 本地调试台 | 接口树选中接口后，下方请求区直接编辑并发送 |
| 请求编辑 | 「Header / Query / Path / Body / Cookie / Response」切换，参数表可勾选、新增、删除和编辑行 |
| Body 模式 | none / form-data / urlencoded / raw；raw 可选 JSON、XML、HTML、Text |
| 发送历史 | 每接口最近 20 条，可看请求/响应并回填请求参数 |
| 调试当前文件接口 | `Apipost: 调试当前文件接口` / `Alt+\` |
| 拉取云端接口 | `Apipost: 拉取云端接口`（写出 `.apipost/remote.md`） |
| 保存请求/响应记录 | 调试台「保存记录」（写出 `.apipost/records.json`）；「记录」标签页可查全部记录 |
| 响应详情 | 发送后自动进入 Response：Pretty / Raw / Preview / Headers / Cookie |
| 保存记录查询 | `Apipost: 保存记录查询` / 工具菜单 |
| 帮助与联系 | 工具菜单「Apipost: 帮助文档」「联系我们」 |
| 复制地址/路径/请求体 | 编辑器及接口树右键支持复制完整URL、复制URL和复制全部URL；单条按声明顺序取第一条，全部路径每行一条 |
| 类转 JSON | 编辑器右键「Apipost: 类转 JSON」 |
| 手工接口 | 手动 APIs 页签支持目录层级；调试台「保存请求」可保留非敏感参数与 Body |
| 选择团队与项目 | `Apipost: 选择团队与项目` |
| 设置 Token | `Apipost: 设置 Token` |
| 账号密码登录 | `Apipost: 账号密码登录` |
| 上传环境 | `Apipost: 上传环境` / 树工具栏「分享」旁的命令 |
| 生成分享链接 | 树工具栏「分享」/ `Apipost: 生成分享链接` |
| 测试连接 | `Apipost: 测试连接` |
| OpenAPI 3.0 导出 | 工具栏「导出 OpenAPI」/ `Apipost: 导出 OpenAPI`，写出 `.apipost/openapi.json` |
| Markdown 文档导出 | 工具栏「导出 Markdown 文档」/ `Apipost: 导出接口文档`，写出 `.apipost/api.md` |
| 上传或更新 | 开启设置 `updateExisting=1` 或执行 `Apipost: 上传或更新选中接口`，按云端 `target_id` 覆盖更新已有接口 |
| 接口模型预览 | 请求区「模型」页签 / `Apipost: 预览接口模型`，展示请求与响应字段表及示例 JSON |
| `.http` 路径补全 | `.http` 请求行输入 `/` 后的路径时补全上次扫描到的接口 |

同时注册了 `contributes.endpoints`，接口会出现在 OpenIDEA 的
**Search Everywhere** 和 HTTP Client 的接口视图里。

工具窗只有一个入口，内部是「自动 APIs / 手动 APIs」两个页签。两页都采用
与 IDEA 版一致的上下分栏：上方是接口树，下方固定请求/响应区。自动接口树按
模块 › 包 › 类 › 接口分层，手动接口树支持嵌套目录；选中接口后可直接在下方
编辑 Query/Path/Header/Cookie/Body 并发送，Response 页签展示最近一次响应。
顶部工具栏提供刷新、展开/折叠、上传、生成 `.http` 和环境切换，右键菜单提供
跳源码、上传、复制地址、手动接口增删改等操作。

## 安装

```sh
openidea-plugin build .          # 编译 + 校验，产出 dist/plugin.wasm
openidea-plugin link .           # 开发期：直接加载本目录
```

或打包后安装：`openidea-plugin pack .` 生成 `.oiplugin`，在
**Settings › Plugins › Install Plugin from Package File…** 里选中。

首次加载会请求这些权限：

- `project.read` / `editor.read` / `storage` / `events` / `secrets`（必需）
- `editor.read`：读取当前源码和光标位置，支持普通 DTO 类转 JSON 及复制接口请求体
- `project.write`：把生成的 `.http` 写进项目的 `.apipost/` 目录
- `net:open.apipost.net`：同步接口
- `net:localhost` / `net:127.0.0.1` 及对应 `net.http:`：在本机回环地址调试接口
- `net:setting:defaultHost` / `net.http:setting:defaultHost`：调试设置里的默认 Host
- `net:setting:serverUrl` / `net.http:setting:serverUrl` / `net:ask`：自建 Apipost 服务
- `build.read`、`fs.read:~/.m2`、`fs.read:~/.gradle`：解析依赖 Jar 中的 DTO；不授权时自动降级

发送调试请求依赖 OpenIDEA 的网络权限。首次升级到包含 `net:localhost` 等新权限的
版本后，需要在 **Settings › Plugins › Apipost Helper › 权限** 中确认一次；
否则页面会提示 `permission denied`。

## 配置

**Settings › Plugins › Apipost** 分为连接、调试、上传与扫描三页：

| 项 | 默认值 | 说明 |
| --- | --- | --- |
| `serverUrl` | `https://open.apipost.net` | 私有部署改这里 |
| `defaultHost` | `http://localhost:8080` | 生成 `.http` 时的服务地址 |
| `language` | `zh-cn` | 同步时的 `Apipost-Language` |
| `parentId` | `0` | 上传目标目录 ID，`0` 为项目根目录 |
| `globalHeaders` | 空 | 每行一个 `Name: value`，写进每个请求 |
| `hostPrefix` | 空 | 上传时拼在路径前的 Host，例如 `http://api.example.com` |
| `responseStrategy` | `1` | `1` 覆盖成功/失败响应期望，`-1` 不覆盖 |
| `annotationMappings` | 空 | 每行 `MyGet=GetMapping` 映射自定义注解 |
| `paramNamingRule` | `keep` | 上传时参数名风格：keep/camel/snake/pascal/flat/upper/macro/title |
| `uploadRouteType` | `module_class` | 上传方式：module_class 建模块+类目录，class 只建类目录，choose_dir 上传前选目录 |
| `authType` / `authValue` | `none` / 空 | 调试台认证：basic 用 `用户名:密码`，bearer 用令牌 |
| `paramFilterList` | 空 | 每行一个参数名，上传时剔除 |
| `paramMappingList` | 空 | 每行 `原名=目标名`，上传时改名 |
| `paramHasParentField` | `1` | 请求体是否包含父类字段 |
| `uploadEnvName` / `uploadEnvServers` | 本地开发 / 默认服务器=… | 上传到云端的环境 |
| `debugEnvs` / `debugEnv` | 空 | 每行 `环境名=前置地址`；树工具栏可临时切换当前环境 |
| `responseWrap` | `1` | 响应正文自动换行 |
| `latestVersion` | 空 | 填写后状态栏在版本不一致时提示升级 |
| `updateExisting` | `0` | `1` 时同步已有接口按云端 `target_id` 上传更新，`0` 跳过 |
| `dependencyJars` | `1` | `1` 时解析 Maven/Gradle 依赖 Jar 里的 DTO，`0` 只扫项目源码 |

Token 走系统钥匙串（`Apipost: 设置 Token`），不进配置、不进代码仓库。
插件只把 secret 占位符放进请求头，由宿主填充明文。
手动请求与发送历史写入插件存储前会清掉常见敏感字段与文件路径；项目内
`.apipost/records.json` 也会对敏感请求字段做隐藏。隐藏按参数逐个处理并保留字段名：
JSON body、`x-www-form-urlencoded` 和 `multipart/form-data` 三种形态都覆盖，
form-data 的文件行只留占位，不写项目内路径。实际发出的请求和界面预览不受影响，
脱敏只作用于落盘文本。响应下载仍只支持项目内文本，
二进制响应可预览但暂不能保存；文件上传仅允许选择项目内文件。

## 与线上协议的差异

本插件按 Apipost 线上开放接口的实际行为实现，不是照抄官方 IDEA 插件：

- 团队/项目树接口返回的是 `team_id` / `project_id`（下划线），
  官方插件实体里是 `teamId` / `projectId`，两边都要认，只认一种会得到「0 个项目」。
- 上传接口 `/plugin/idea/v1/api_upload` 的报文是全下划线：
  `response_strategy`、`project_id`、`target_type`、`target_id`、`parent_id`、`mark_id`，
  嵌套层是 `pre_tasks` / `post_tasks` / `query_add_equal` / `raw_parameter` /
  `raw_schema` / `is_check_result`，参数是 `param_id` / `content_type` /
  `file_name` / `is_checked` / `not_null` / `field_type`。
- `target_id` 和 `param_id` 服务端只认数字，超过 16 位会被当占位符文本导致解析失败，
  所以统一压到 15 位（哈希取模）。`target_id` 由「方法 + 路径」决定，重复上传同一个接口会命中。
- 重复上传返回 `10003`，会整批失败。上传前先拉 `/plugin/api/v1/list`，
  默认跳过已存在的接口；开启 `updateExisting` 时把已有云端 `target_id` 放回上传报文
  尝试覆盖更新，服务端仍拒绝时保留原接口并在结果里列出。云端返回的 id 有时是十进制
  有时是十六进制字符串，两种解释都收集后再比对。
- 上传结果按项目模块统计新增、更新、跳过、失败数量。

## 用法

1. 打开 Spring 项目，点右侧 **Apipost** 工具窗口，等首次扫描完成。
2. 点 `Apipost: 设置 Token` 粘贴 Token（Apipost › 个人设置 › 开放接口）。
3. 点 `Apipost: 选择团队与项目` 选目标项目。
4. 右键任意接口 / Controller / 包 → **上传到 Apipost**；
   或点 **生成 .http**，在打开的请求文件里直接点行号槽的运行按钮调试。

## 扫描范围与已知限制

支持：

- `@RestController` / `@Controller` + `@RequestMapping` 基路径
- `@GetMapping` / `@PostMapping` / `@PutMapping` / `@DeleteMapping` /
  `@PatchMapping` / `@RequestMapping(method = …)`
- 一个方法声明多个路径（`@GetMapping({"a", "b"})`）
- 路径常量（`@GetMapping(ApiPaths.USER)`）
- Swagger `@ApiOperation` 摘要/描述、`@ApiIgnore` / `@Hidden` 忽略标记
- `@Deprecated` 与 Javadoc `@deprecated`，树上标注「已废弃」
- Javadoc `@param` / `@return` 描述
- `@PathVariable` / `@RequestParam` / `@RequestBody` / `@RequestHeader` /
  `@CookieValue` / `@RequestPart`
- Kotlin：`@RestController` / `@RequestMapping` / `fun` 参数 `name: Type`、`data class` 构造字段
- JAX-RS：`@Path` / `@GET` / `@POST` / `@PUT` / `@DELETE` / `@PATCH` 与
  `@PathParam` / `@QueryParam` / `@HeaderParam` / `@CookieParam` / `@FormParam`
- OpenFeign：`@FeignClient(path = "…")` 接口与 Spring 映射注解
- 依赖 Jar 内 DTO：字段、泛型签名、`@NotNull` / `@NotBlank` / `@Deprecated` / `@Schema(description)`
- DTO 字段展开：支持 `Outer.Inner` 静态内部类、泛型、数组、嵌套对象，
  并沿 `extends` 向上追三层（覆盖分页基类）
- `@NotNull` / `@NotBlank` / `@Schema(requiredMode)` 必填标记

扫描策略：先用 Find in Files 检索 `@RestController` / `@Controller` /
`@Path` / `@FeignClient` 定位 Controller 与 Feign 接口文件（`.java` / `.kt`），
只解析这些文件；请求体 DTO 再按类名反查声明位置补齐。不再逐个读取全部源码，
2357 个 Java 文件的项目只需读 62 个文件，约 1 秒完成。检索不可用或结果为空时
自动退回文件遍历（上限 3000 个）。
树底部会显示「接口数 · 扫描文件数」，触顶时提示可能不完整。

已知限制：

- 依赖 Jar 内 Controller 方法注解（当前只补 DTO；不解析 Jar 中的 Controller 方法）
- 接口继承和自定义组合注解仅支持已识别的 Java 声明与显式注解映射，重载及跨包同名场景待验证
- Web 登录（当前支持 Token 与账号密码登录；成功登录尚待真实账号验证）
- Scala 源码（不做）

## 开发

```sh
cargo build                      # 本机逻辑编译（含 mock host）
openidea-plugin build .          # wasm 目标 + 安装前校验
openidea-plugin check .          # 只校验
```

代码结构：

- `src/scan.rs`：字符级 Spring / Kotlin / JAX-RS / OpenFeign 扫描器，屏蔽注释和字符串后按括号结构解析
- `src/apipost.rs`：Apipost 协议（团队树、上传报文）
- `src/export.rs`：OpenAPI 3.0 与 Markdown 文档生成
- `src/jar.rs`：Maven / Gradle 依赖 Jar 内 DTO 解析（带进程内缓存）
- `src/http_file.rs`：`.http` 文本生成
- `src/view.rs`：接口树渲染与 key 编解码
- `src/web_view.rs`：Web 工具窗状态、消息协议与树/草稿序列化
- `web/`：自动/手动 APIs 的 HTML、CSS 与交互脚本
- `src/lib.rs`：命令、视图、endpoints provider

## 许可与第三方声明

本插件以 MIT License 发布，见 [LICENSE](LICENSE)。

发行包中的 `dist/plugin.wasm` 由 OpenIDEA plugin SDK（`openidea-plugin`，tag
v0.1.59，Apache License 2.0，Copyright 2026 OpenIDEA contributors）编译而来，
因此同时随包分发 SDK 的许可证全文与署名：

- [COPYING](COPYING)：Apache License 2.0 完整文本，与上游仓库的 `LICENSE` 一致
- [NOTICE](NOTICE)：SDK 版权、出处与其余编译期依赖的许可说明

