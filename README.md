# Apipost Helper for OpenIDEA

仿 IntelliJ **Apipost-Helper 2.0** 的 OpenIDEA 插件：扫描 Spring Controller，
在侧栏形成「包 › Controller › 接口」树，双击跳源码，右键生成内置 HTTP Client
请求或同步到 Apipost 云端。

插件 API 1.22（OpenIDEA 0.1.59），构建产物 `dist/plugin.wasm`，约 395 KiB。

## 功能

| 功能 | 入口 |
| --- | --- |
| 接口树 | 右侧工具窗口 **Apipost** |
| 刷新扫描 | 树工具栏「刷新」/ `Apipost: 刷新接口树` |
| 跳到源码 | 双击接口行，或右键「跳到源码」 |
| 生成 `.http` | 树工具栏「生成 .http」，或右键接口/类/包 |
| 上传到 Apipost | 树工具栏「全部上传」，或右键接口/类/包 |
| 上传当前文件 | 编辑器右键 `Apipost: 上传当前文件的接口` |
| 选择团队与项目 | `Apipost: 选择团队与项目` |
| 设置 Token | `Apipost: 设置 Token` |
| 测试连接 | `Apipost: 测试连接` |

同时注册了 `contributes.endpoints`，接口会出现在 OpenIDEA 的
**Search Everywhere** 和 HTTP Client 的接口视图里。

## 安装

```sh
openidea-plugin build .          # 编译 + 校验，产出 dist/plugin.wasm
openidea-plugin link .           # 开发期：直接加载本目录
```

或打包后安装：`openidea-plugin pack .` 生成 `.oiplugin`，在
**Settings › Plugins › Install Plugin from Package File…** 里选中。

首次加载会请求这些权限：

- `project.read` / `storage` / `events` / `secrets`（必需）
- `project.write`：把生成的 `.http` 写进项目的 `.apipost/` 目录
- `net:open.apipost.net`：同步接口
- `net:setting:serverUrl` / `net.http:setting:serverUrl` / `net:ask`：自建 Apipost 服务

## 配置

**Settings › Apipost**：

| 项 | 默认值 | 说明 |
| --- | --- | --- |
| `serverUrl` | `https://open.apipost.net` | 私有部署改这里 |
| `defaultHost` | `http://localhost:8080` | 生成 `.http` 时的服务地址 |
| `language` | `zh-cn` | 同步时的 `Apipost-Language` |
| `parentId` | `0` | 上传目标目录 ID，`0` 为项目根目录 |
| `globalHeaders` | 空 | 每行一个 `Name: value`，写进每个请求 |

Token 走系统钥匙串（`Apipost: 设置 Token`），不进配置、不进代码仓库。
插件只把 secret 占位符放进请求头，由宿主填充明文。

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
  已存在的直接跳过。云端返回的 id 有时是十进制有时是十六进制字符串，两种解释都收集后再比对。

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
- `@PathVariable` / `@RequestParam` / `@RequestBody` / `@RequestHeader` /
  `@CookieValue` / `@RequestPart`
- DTO 字段展开：支持 `Outer.Inner` 静态内部类，并沿 `extends` 向上追三层（覆盖分页基类）

扫描策略：先用 Find in Files 检索 `@RestController` / `@Controller` 定位
Controller 文件，只解析这些文件；请求体 DTO 再按类名反查声明位置补齐。
不再逐个读取全部 `.java`，2357 个 Java 文件的项目只需读 62 个文件，
约 1 秒完成。检索不可用或结果为空时自动退回文件遍历（上限 3000 个）。
树底部会显示「接口数 · 扫描文件数」，触顶时提示可能不完整。

第一版**不做**：

- 依赖 jar 里的类型解析（只扫项目内 `.java`）
- 复杂泛型、接口继承的映射、自定义组合注解
- 账号密码登录（只支持 Token）
- Kotlin 源码（清单里预留了 `.kt`，扫描器目前只解析 Java 语法）

## 开发

```sh
cargo build                      # 本机逻辑编译（含 mock host）
openidea-plugin build .          # wasm 目标 + 安装前校验
openidea-plugin check .          # 只校验
```

代码结构：

- `src/scan.rs`：字符级 Spring 扫描器，屏蔽注释和字符串后按括号结构解析
- `src/apipost.rs`：Apipost 协议（团队树、上传报文）
- `src/http_file.rs`：`.http` 文本生成
- `src/view.rs`：接口树渲染与 key 编解码
- `src/lib.rs`：命令、视图、endpoints provider

