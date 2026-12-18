# Hanlin

本仓库遵循[PerishLab 交付治理](https://github.com/PerishLab/.github/blob/main/GOVERNANCE.md)；该文件规定组织级 Issue、拉取请求、验收、版本与发布政策，本文件仅规定 Hanlin 的责任和技术边界。开始工作及交付或关闭 Issue 前须重读治理文件。

## Question

如何让受托协调者通过可复用能力模板，把有界完整任务交给异构模型订阅下的常驻单 session 编码 harness，并协调责任席位、增量消息、按需唤醒、独立验证及不确定送达的可见停机？此前由用户在隔离 session 间手动搬运上下文，或被锁在各厂商不互通的黑箱协作中。

## Responsibility

Hanlin 是本机、自包含、兼容多种 harness 的工程协作控制面。它负责 Formation、Seat、Worker 与 Binding 生命周期，Template 供给选择，共享 Post 与读者 Cursor，Obligation 分派与验证交接，以及 adaptor 送达和执行观察的持久记录。内部对象采用直接工程术语。

### Current baseline

受治理的 Rust workspace 位于 `crates/lib` 与 `crates/cli`，依赖方向为 `cli -> lib`。`Store` 基于 `radicula-lock` 提供原子本地账本；CLI 提供 `serve`、`commission`、`post`、`read`、`mount read`、`wait`、`usage`、`obligation` 与 `skill` 等接口。Wharf 负责 `plumb.toml` 声明的 Linux x86_64 GNU 和 Windows x86_64 MSVC 发布包；Product Skill 由 Wharf Depot 按发布代交付。

常驻 Worker Adaptor 支持 `agy`（ACP stdio）、`codex`（app-server）、`grok`（ACP JSON-RPC）与 `santi`（同步 HTTP/SSE，`santi:<provider>/<family>/<scenario>[@effort]`），并与上游 Caller Adaptor 配合。各 adaptor 禁用厂商 swarm，单独执行叶 session。`santi` 按席位绑定并复用 Strand（`POST /api/v1/strands` 或 `PATCH /api/v1/strands/{id}/inference`），向 Strand 注入非秘密模板 env、`HANLIN_DEPTH=1` 与 `HANLIN_CWD`（凭据经本机 env、仓库 `.local/secrets/santi.toml` 或 `client.toml`/`catalog-operator` 发现且绝不写入账本），首轮附带 worktree 锚点与 primer，经 SSE 与持久 receipt 确认完成并汇总多轮 `thinking[].round.usage`，断连时不重放 `POST /send` 而报告 `unknown`。`agy` 使用 `ANTIGRAVITY_CONVERSATION_ID` 和 `agentapi send-message`；Codex 绑定可回连的 app-server thread，通过 `turn/start` 或精确 `turn/steer` 唤醒。只有明确确认旧 turn 已结束且 thread 空闲时才重启 turn。无入站 socket、非 loopback 或 `wss` endpoint、仅 `notLoaded` 的 thread 均报告 callback 不可用，不盲目重送。显式 `--mention coordinator` 与异常 halt 立即唤醒；仅全部 author 和 verification obligations 结清后，才幂等发送一次 `quiescent` settlement。

`commission --no-serve` 供外部 daemon supervisor 使用；`post --mention <seat> --reply` 建立需回复的责任并唤醒或 steer 目标席位。Windows 下后台拉起 `hanlin serve` 时，若 `CREATE_BREAKAWAY_FROM_JOB` 因权限被拒且当前进程位于作业对象链内（含直接或嵌套外层启用 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` 的受限作业对象），则拒绝静默回退为同作业子进程，改经本机 WMI COM `Win32_Process.Create` 在同用户会话内脱离拉起并由 `serve` 自持追加 `logs/serve-<formation>.log`；脱离拉起失败或返回码非零时显式报状态错。Windows `Session 0` 下运行依赖交互桌面凭据柜的 adaptor（如 `agy`）失败或触发认证错误时，预检诊断会明确指出处于隔离的 `Session 0`（无法访问交互桌面 `Session 1` 的 Windows Credential Manager）并提示改在交互桌面会话（如 `Bagua` 工作区）启动。`read` 可只读回看历史 Post；`mount read` 以 stdin/stdout JSON v1 提供绑定 Origin 的不透明分页与 cursor，文本终端安全，响应上限 32 行及 64 KiB。`wait --settled` 可阻塞等待结清或 `unknown`、`failed`、`limited`、`auth` 观察。`usage` 只读汇总 turn、原生 token（`input`、`cached`、`cache_write`、`output`、`reasoning`、`total`）、duty、耗时、覆盖率与交付一次通过/修复轮次；未报告的 token 保持 `null`（文本为 `unreported`），从不把省略写成 `0`。账本只记用量事实与观察墙钟 `at`（epoch ms）；费率与金额不写入 `ledger.json`。查询时若存在 `<hanlin_home>/rates.toml` 则按 `vendor:model` 精确优先、最长前缀 `*` 通配匹配外置费率（每百万 token 的 `CNY`/`USD` 等，或 `billing = "subscription"`）；缺省文件不是错误，切片为 `unpriced`。`--rates PATH` 覆盖该路径且文件必须存在并可解析。`hanlin usage` 支持 `--formation`、`--since`、`--until`（epoch ms、10 位 epoch 秒、RFC3339 `YYYY-MM-DDTHH:MM:SSZ` 或 `YYYY-MM-DD` UTC）、`--vendor`、`--tier`、`--rates` 与全局 `--json`。

Santi 的完成回执可能先于暂停消息。普通完成须在运行时把已完成 Turn 的 `finish.span` 对到同一 Turn 的 `thinking[].id`，且末轮 `round.calls` 为空数组。交接、压缩和共享内存暂停用系统消息与 `inbox_drain` 的来源、序号及 `committing_turn_id` 核对承接者，最多跟踪八跳。运行时先读事件再读 Turn，后继完成后须再查消费记录，避免漏掉运行中吸收的新输入。同一 Turn 混入多项输入时报告 `unknown`。旧快照缺少终态或归属证据时每跳最多检查十六次，缺证不计作完成。仅按关联 Turn 汇总一次用量。

四厂商测得字段：`santi` 汇总相关 `thinking` 轮次的 `input`/`cached`/`cache_write`/`output`/`reasoning`，显式 `total`/`total_tokens` 优先否则 `input+output`；`codex`/`grok`/`agy` 经共用 meter 识别 `inputTokens`、`cachedReadTokens`/`cacheReadInputTokens`、`cacheWriteTokens`/`cacheCreationInputTokens`、`outputTokens`、`reasoning` 与 `totalTokens`。`codex` 在 `turn/completed` 的 `/params/turn/usage` 或 `/params/usage` 上回退。任一轮均无用量字段则为 `None`/`unreported`。

### 多编队用量

运行 `hanlin --json usage --formation FIRST --formation SECOND` 读取显式编队集合。重复 ID 只计一次，任一 ID 未知则拒绝。多编队使用单一账本快照，时间边界含端点，时间按观察的 `at`，厂商与档位按历史 Binding。缺少筛选所需证据的完成回合另记排除数。单次 `--formation` 及其 `--responsibility` 沿用原口径。

原始 token 合计只覆盖各字段有报告的完成回合。可比 input 和 output 分别汇总完整输入与输出。已包含的缓存和推理不再加一次，计算未缓存输入和非推理输出时只扣除可证的子集。原始 `total` 独立展示。Codex 默认缓存读写包含于输入、推理包含于输出。其它布局缺证时保持未知，可由匹配费率规则显式声明 `input_includes_cached`、`input_includes_cache_write` 和 `output_includes_reasoning`。按字段列出覆盖回合数，缺报或矛盾字段不补零。费率规则仅标识订阅、计量计费或无费率，多编队汇总不估算金额或节省额。

缺报回合可按编队、席位、Binding 和观测 ID 定位。回执没有上游原因时显示未知，失败观测独立计数。用量按厂商、职责、关联义务的当前交付状态和派发证据汇总。交接要求同义务已有旧 Binding 证据，重试要求同 Binding 先前有未成功观察并重新派发，提醒要求直接回执。忙时追加只展示关联观测，混合或缺少回合证据的用量归入无法归因。证据不包含请求正文或持久会话标识。

### Usage responsibility

`hanlin --json formation review-evidence --id ID` 的 `comparisons` 用原委托谱系连接首交与退修、复核与复验，以及显式续开。改派须有原生记录和相邻的历史 Binding。同义务同 Binding 的连续可归属回合可对照。各侧列出义务、历史 Binding、观察编号和字段覆盖。退修和复验可能改变范围，指标变化仅描述实测量。派发回执至开工的时长和原生回合耗时分别给出，多回合值为各自的求和，编队墙钟不由这些值推算。对照可能引用同一回执，不能跨项求和。

指标原值可包含部分覆盖，差值要求双方都完整。零基准保留绝对变化，百分比为空。Token 差值要求相同的历史厂商、请求模型及已确证模型字段。缺报、未选中及混合回合保留原证据和覆盖缺口。历史材料缺少可证关系时可返回空数组。

`hanlin usage --formation conv-vectors13 --responsibility` 查看文本证据。用 `hanlin --json usage --formation lineage-1212-1417 --responsibility --since 2026-12-12 --until 2026-12-13` 查看带入组窗口的 JSON。窗口按原 Implement 的创建时间入组，边界含端点。给定窗口时缺少创建时间的义务列入 `unknown_enrollment`，其余入组责任读到当前账本，包含窗口之后的回执与裁决。现有 usage、first_pass 和 vendor/tier 的统计范围各沿用原口径。

`enrolled` 是按原 Implement ID 计的分母。`counts` 每项原委托只进一类。合链用同编队的 `against`、调查父义务和显式接续记录。旧账本缺少关联时保持原状。交付路径只有唯一终点且必要义务已裁决时，才可据交卷 Binding 认定最终交付。平行修复终点、单有批准但缺交卷证据等情况保留 `unknown`。未结义务与执行失败分别展示，保留已经处置的历史状态。

`first_binding` 依赖原席位的 Binding 序列及直接关联的观察或交卷。`observed_binding_transfers_at_least` 是原义务上有直接证据的不同 Binding 数减一（下限为零），可包含启动失败，实际开工看 `started` 回执。逐 Binding 展示派发、提醒、忙时追加、失败与迟到观察。`active_binding` 仅表示查询时席位持有人。辅助按显式子席工作或恢复记录取证，正式 Verify 单列。协调者署名可证明根席发帖，根席主持的恢复可由 `resume` 关联。自然人身份、根席手工改派、纠偏、代做和实际裁决者缺少结构化证据时保持未知。自动改派仅凭与原义务观察相连的 supply 记录归属。

调度与开工分别取原义务最早被记录的对应观察，缺失的时间保持未知。裁决时点取实际裁决事件。旧账本缺证时，已结链用已裁决责任的最晚创建时点另列可证下界。正文、产物、裁决理由及会话标识不进入责任投影。没有责任关联的板信号以全编队背景单列，空证据列表表示未观察到相应事实。辅助与介入次数本身不给出绩效判断。

`usage` 的 `rejection_to_repair` 按原 Implement 创建时间入组，每次被拒 Verify 计一次。起点为该 Verify 的退回事件，终点为同编队按账本编号首个显式指向它的 Repair 登记。厂商和档位不筛选这些间隔。缺证、未配对和逆序分别计数。覆盖率用可计算数除以退回数，分母为空时未知。精确样本含零，P50 和 P90 按升序取向上取整的百分位秩，明细按时长降序列出。间隔不能证明闲置。

### 调查与接续

开启 assist 后，`commission --assist` 将每项调查关联到父 Binding 所持的具体 Implement。该席只有一项待结 Implement 时自动选取，多项时使用 `--parent-obligation ID`。调查结束时按原关联展示每项义务与回帖。接管只改变接收席，调查仍归原目标。未接管的调查挡住所属 Implement 的结清，换绑等 Binding 级约束仍检查该 Binding 的全部在途调查。

协调者用 `hanlin obligation assign --duty implement --continues ID --reason TEXT` 在同一编队续开一项交付。可选当次 Implement 或它唯一已裁决的终点 Repair。先完成当次交付与复核，逐次接续时选择最近一次。续开后，早先交付的交卷与裁决继续保留。上次批准后的接续标为纠错。待结、跨编队、歧义、已接续和与 `--against` 同用均拒绝。换绑和替代收尾仍用各自命令。

`hanlin --json usage --original ID` 从最初的 Implement 查看调查、复核、退修和接续，列出首次裁决、最终裁决与未结义务。交付分母按原委托计一次，首次通过沿用首次交付的裁决，最终批准或拒绝取唯一已裁决的终点。通过 `hanlin obligation evaluations --original ID` 查每项义务和历史 Binding 的履职证据，通过 `obligation read --obligation ID` 回读原交卷、裁决与接续理由。

按根查询时，时间窗按原委托创建时间入组，入组后读取整链至当前账本。回执按观察 ID 去重，按观测绑定归集，厂商与档位筛选使用历史绑定。只汇总直接关联且能确认归属的回执。逐字段报告用量覆盖，缺报保留未知。计量档位切片须每个完成回合均具备估值所需字段与已知计量布局才给出金额。成本合计汇总有金额的切片。

### 失效待办

`hanlin obligation relieve --obligation ID --substitute ID --reason TEXT --key KEY` 只收尾两类未结项：失效的复核，或已被答复的重复提醒。调用时核验替代义务仍在同一账本内，并核对职责、任务摘要、受测产物、复核角色、原义务状态和替代裁决。替代义务可以属于其他编队；账本只记录义务编号和编队引用，不把 `against` 指到编队之外。

缺证、范围不一致、替代未批准、复核席与作者为同一人或同一血统（任一侧编队要求 `--distinct` 时）、席位仍在执行，或本地仍有未收尾的复核时，命令拒绝且原状态不变。因此不能用它跳过仍需要的复核。复核任务摘要必须与替代复核相同；父任务摘要和树相同但复核范围更窄或更宽都拒绝。摘要中的材料引用先按各自编队、用不可漂移的修订解析再比较，同文摘要指向不同正文时拒绝。受测产物中的 `[[material:NAME]]` 按各自编队解析正文后比较，同名不同正文拒绝。未写修订号的引用只有在该材料仍只有一个修订时才能证明裁决当时的树；批准后再修订不能把新正文算进旧复核。显式写出的复核目标必须和该复核自己的父交付是同一受测对象；原复核、替代复核，以及用替代复核收尾父交付，都要分别核对。复核没有 artifact 时，受测对象沿用 against 指向的父交付。父交付相同不能代替一份写明了另一对象的复核。只有本地路径、没有可解析正文时视为缺证。`unknown`、`release`、`revoke`、仅把席位标成 `stale`，或这些组合，都没有证明复核已经终止。席位已经没有当前 Binding 时，仍要看该义务最近一条未终止送达。只有当前 Binding 上最近一条 `failed`、`limited` 或 `auth` 观察才是失效复核。更早的失败不能盖过之后的 `started` 或 `unknown`，也不能代替新 Binding 上仍在途或未知的进度。重复提醒必须指向本编队真实回复帖的序号，作者与正文一致，且该帖提及原席位。比较问题时按引用出现的位置就地代入材料正文，并保留题文其余部分。未写修订号的问题引用同样只有该材料仍只有一个修订时成立；`[[material:NAME@N]]` 在之后新增修订后仍指向第 N 版。去掉引用再比较会把不同位置当成同一题。自动晋升摘要里的本地父义务编号可以不同，括号中的范围必须相同。重复提醒同样不能借历史失败越过当前未决送达。拒绝不改写原观察。

收尾把原义务标为 `relieved`，并追加一条处置记录，保留原失败观察、阻塞原因、交卷和裁决原文。这不是批准，不新增交卷，也不改变一次通过、拒绝和失败计数。同一键和相同内容再次调用返回原记录；内容冲突或义务已进入其他终态时拒绝。此后迟到的 `submit` 和 `judge` 不能改写该义务。其他未结义务保持不动。仅当没有仍阻塞收队的义务时 `close` 才能成功。义务尚未收尾时，失败观察会使 `wait --settled` 因未知送达返回；收尾后该观察和失败计数仍在账本中，不再把这条义务当成未决未知。没有失败观察时，这些义务不再使 `wait` 继续等待。责任投影在对应义务下给出 `relief` 引用。

### 编队共同决策

根协调者用 `hanlin material decision show|set|clear` 查看、指定或撤销共同决策，默认无指定。`set` 传当前的 `--reference NAME@REV`，`set` 和 `clear` 均传 `show` 返回的 `--base` 代号。指定后仅协调者可按材料修订基线更新该材料。核对时同时看指定代号和固定引用。同名材料更新可只改变引用。指定、清除和修订不发帖、不派新义务、不推进读者游标。关闭后仍可回读。

正常派发使用当时的固定引用。服务在有待结 Implement、Repair 或 Verify 的执行回合中发现决策变化时，向支持追加消息的相关席位提示前后版本。空闲席位、二层调查席和 Santi 不接收这种在途提示。连续变化可能合并，提示只表示准备发送时的状态。定向帖按板序确定发布时间，收到较早的帖子时应核对其适用范围。共享写入、交卷或批准前用 `material decision show` 核对最新版本，按需读固定材料。派发准备记录关联当次 Binding，实际送达仍看观察回执。回执不能证明执行席已读或已采用。

作者用可重复的 `obligation submit --basis NAME@REV` 声明实际采用的固定修订。交卷保存当时的共同决策，能比较时用 `declared_matches_current` 表示声明中是否包含该修订。无声明时保持未知，不从产物中的引用推断已读。复核与退修保留原始委托。待结 Verify 可用 `obligation read` 的 `decision_context` 比较作者声明、交卷、复核派发和查询时的决定。有相关决策证据时，批准 Verify 会把批准时的比较写入该复核义务的 `decision_basis.approval`，后续修订不改写它。历史记录缺证保留未知。差异供复核判断，不自动阻断交卷、废卷或改派。

### Core objects

- **Formation**：有界协作单元，定义目标、席位、委派拓扑、完成权威、自动修复上限 `--repairs`（默认 `1`）、可选严格异构模型血统验证 `--distinct`，以及可选上游 Caller 回调和不可变 Origin。Origin 由 runtime、instance namespace、native session ID 组成；回调包含 vendor、target、mention cursor、settlement digest、error，并可含 Codex instance 与防重送 watermarks。
- **Seat / Binding**：Seat 是责任槽，可空置、持有一个有效 Binding 或等待重新分配且保留未结责任。Binding 是绑定 worker instance 与临时角色的单调 lease；主动释放、断连观察和权威撤销是不同事件。旧 Binding 不得代表席位发言、结清或释放。
- **Template / Tier**：Template 是按领域组织的能力与权限配置；各固定 Tier（`light`、`standard`、`heavy`、`leader`）指定经验证的 `(vendor, model, effort?)` 候选池和 `Policy`（默认 `autonomous`，或 `inherit`），并可通过 `--env` / `--clear-env` 声明通用非秘密环境变量透传（严禁存放密钥或凭据，凭据归 `Runseal` 或厂商自有登录态，构建工具链归 `Plumb` / `Workshop`；不得覆盖保留键 `HANLIN_DEPTH`）。绑定快照记录 template、tier、guidance、模型、effort、entrypoint、env 及后端确证的身份；后端未提供身份时为 `null`。`commission` 与 `seat bind` 均须显式传 `--tier`。
- **Post / Cursor**：Post 是有序共享板消息；sequence、提及、读者确认和需回复责任互相独立。
- **Material**：Formation 内的具名公共文本。协调者及有当前 Binding 的可写席位均可创建或修订。名称指向最新版本，`name@revision` 固定到历史原文。修订提交基于的版本号，同一基线并发写入只接受一次。材料随 Formation 保留，关闭后可列举与读取。
- **Obligation**：针对 Post 或 artifact、由目标 Seat 承担的实现、修复、独立验证或决策责任，驱动按需唤醒。
- **Observation**：adaptor 报告的送达或执行事实（`queued`、`accepted`、`started`、`completed`、`unknown`、`failed`、`limited`、`auth`），与 Hanlin 记录的责任和审查判定分离。首次写入子进程管道记为 `queued`，Binding 处于 Waiting。后端确认执行后才记录 `started`、将 Binding 置为 Running 并开始计时。Turn 可附原生 `usage`、`elapsed_ms` 与墙钟 `at`；未报告字段保持 `null`，兼容旧账本。费率表只在 `usage` 查询时估值。

### 协调请求与接替进度

绑定席位请求协调者处理时，在发帖命令中加 `--mention coordinator`，例如 `hanlin post --formation ID --author verifier --binding BID --key review-resume --mention coordinator --body "@coordinator 请恢复复核"`。正文以独立的 `@coordinator` 开头却缺少该参数时拒绝写入。普通证据帖省略该参数，引用时使用引号或代码标记。相同请求沿用原键重试，新请求换键。`status.posts` 按绑定席位的帖序号列出证据。普通留板的 `callback` 为空，协调请求有请求时间 `at`（epoch 毫秒）及回调状态。`pending` 待发送，`delivered` 仅表示回调端接受，`unknown` 表示送达未知，`failed` 为真表示回调返回错误。无绑定、原目标变化、回调隔离、服务停止且待投或送达未知时查看 `manual_followup`，主动回读帖子。请求只投原厂商、目标和实例，缺少逐帖证据的旧请求与送达未知的请求不重发。

`status.escalations` 的 `waiting_seconds` 在接手或恢复时停止。协调者用 `obligation acknowledge --obligation ID --block EVENT` 接手后，`acknowledged_seconds` 另计接手至恢复或查询时的秒数。`subsequent_requests` 按板序列出这段时间内编队的绑定席位协调请求，具体关联需回读。接手后没有第二次超时提醒。请求与回调均不代表接手。恢复仍需另行提及被阻塞的席位。

`hanlin status --formation ID` 提供 `progress`。每项进度含义务状态、当前席位和绑定、交卷绑定、最新直接回执及其时间，以及当前与已被接替的最新失败。未关联义务的失败仅作为席位证据，回执的 `obligation` 为 `null`。缺少消费回执时，活动标记、排队和接收仅支持 `execution: unknown`。记录 ID 确定账本顺序，`at` 表示观察墙钟，单位为 epoch 毫秒。

未结义务分别显示从创建和从当前绑定最近回执起的秒数。缺少可用时间时显示 `null`。初次分派尚无回执时仍可查看义务自创建以来的时长。接替席无回执时保留进度未知。已被接替的失败只作为历史展示。闭队后可查历史进度。

### 履职评价

`hanlin obligation evaluations --formation ID` 按原委托、实际义务和历史 Binding 展示评价。手动派发记录协调者，自动晋升 Verify 记录编队复核规则并由协调者评价。需回复 Post 及裁决发出的 Repair 记录实际派发 Binding 或协调者。派发绑定必须仍有效，且不能自评。接替者不能继承前任的评价或评价权。仅观察到辅助发帖时，不建立履职样本。

有直接派发证据且有交卷、绑定的复核裁决或已完成执行回执时，零评价动作默认为通过。最新执行结果为失败、额度耗尽或送达未知时，该回执不能补成默认通过。历史缺证、未开工和已开工但完成未证实分开显示。默认通过不计为派发者显式认可。

发现缺陷时，直接派发者用 `obligation judge --classification defect --defect-type TYPE` 留痕。缺陷类型用小写字母、数字和连字符显式记录。直接派发者也可用 `--classification praise` 给出明确好评，交付获批沿用原裁决口径。评价传实际 `--obligation`、历史或当前 `--subject BINDING`、`--proof submission|judgment|OBSERVATION_ID`、`--key` 和具体 `--detail`，席位派发者传自己的 `--binding`。可区分 `runtime-failure`、`exploration` 和 `unattributed`，材料引用须固定修订。相同键和内容重试返回原记录。用同一键及 `--supersedes EVENT_ID` 纠正当前记录，历史和证据继续可读。拒绝或写入错误显式返回失败。

评价窗口按原委托创建时间入组，边界含端点，已入组样本读到当前账本。分母是每项实际义务上的有据 Binding 次数，未有绑定依据时保留一条无绑定样本，缺失入组时间另计。按模板、职责、角色、档位、厂商、请求模型、已确证模型及推理强度汇总，未报告实际模型保留空值。默认通过和明确好评分别计数，同一次履职可同时有明确好评和缺陷。涉及缺陷的履职每次只计一次，各活动缺陷事件按有效类型分别计数，历史无类型的缺陷事件单列。交付质量、协作事实和用量沿用原查询口径，各项统计不自动改变档位。

`unstarted` 记录尚未选中候选的供给失败。状态、复盘证据、编队列表及收队和席位回执显示空厂商、模型与推理强度，失败观察和已记录的请求约束仍可查询。改派的旧候选也显示为空。评价仍显示该 Binding 的证据，模型分组只纳入已选中候选的样本。用量把这类失败归入未知厂商。已选中后启动失败保留所选候选，履职仍依实际开工或完成证据计算。历史占位按相同口径读取。

## Invariants

协调者在用户确立目标、授权及边界后，负责拆分、选模版、跟进和整合；仅目标改变、权限扩张或边界取舍未决时升级给用户。默认只允许一层委派：worker 继承 `HANLIN_DEPTH=1`，只有根协调者可运行 `commission` 或 `seat bind`；worker 通过 `post --mention coordinator` 请求支持。编队开关 `formation assist` 默认关闭。根协调者显式 `--enable` 后，持有活跃 Implement 责任的 depth 1、`heavy`、`author` 绑定可以用 `commission --assist --binding <id> --tier light --caller none --no-origin --template scout --summary <调查任务>` 同时打开最多两个未结 `light` scout。`standard`、`light`、`leader`、复核席、过期绑定和 scout 都不能开。serve 由有效 Binding 赋予 scout depth 2，普通 RPC 和 Santi 启动拒绝自行指定非法深度。scout 继承父 Binding 的工作目录，经常规模型适配器使用既有工具自主定位、阅读并查找反证。调查指令禁止改写业务文件、执行有副作用的操作、对外发布、调用厂商 swarm 或转派。工作区的只读行为依赖模型遵从指令。Hanlin 核验实际 Binding 并限制子席仅以自己的责任交证，禁止扩大权限、写材料、代父交卷或裁定。子席证据直接发帖回父席，根协调者可观察。未结 scout 挡住父席结清。父绑定释放、撤销、失效、换绑或编队关闭时收拢 scout。根协调者可用 `formation assist --takeover <seat>` 接管在途 scout。迟到回执不能改父产物，未知送达不重放。父席决定是否采纳并接受独立复核。模拟对照用于核对流程和计量，真实使用的收益仍待验证。执行活动、责任归属、artifact 审查是三个独立状态维度，不得合并成单一完成状态。

直接派发者对委托质量负责，并在验收时用明确的事实对照任务与范围。探索性委托先验证最不确定的关键事实，再扩大实现。出现跨产品扩张时先回看用户的原始目标和授权，越界时带证据请示。

### Tier selection

按不确定性与确定性门禁覆盖分别选择 author 和 verifier tier：低不确定、可由强检查覆盖的调查或机械改动用 `light`；常规工程用 `standard`；方向明确但实现或审查困难用 `heavy`；根因未知、架构范围不清时才考虑 `leader`。使用任一 `leader` 前，须先征求用户授权（本次委派已授权则除外），说明剩余不确定性、已尝试的低成本调查或拆分，以及需要 `leader` 的席位数。常规委派按 Template 与 Tier 交给 Hanlin 选择供给。需要异源复核时用 `--verify --distinct` 要求不同模型家族。只有复现实验、运行环境等有明确约束时才指定 `--vendor` 或 `--pin`，并在委派中说明理由。省略两项会沿用席位已有约束，已有合格的活跃 Binding 会复用。

用 `formation create --verify-default` 在创建时启用编队默认复核，已有编队用 `formation verify --id ID --enable|--disable`。`commission --verify` 仅覆盖本席，可用 `--verifier-template` 和 `--verifier-tier` 指定复核模板和档位。省略两项时保留已有覆盖，首次配置时沿用交付 Binding 的对应值。`--no-verify` 关闭本席自动复核，`--inherit-verify` 清除本席覆盖并恢复继承。协调者也可用 `seat verify --formation ID --seat NAME` 查询或以相同选项修改。用 `status` 读取编队默认、异源开关、各席有效配置和来源。旧账本沿用已有的专用配对和手工后备，直至显式配置。配置修改只影响之后分派的交付义务，既有义务继续使用记录的配对和覆盖项。

Seat 名称 `verifier` 与 `verifier-*` 保留给验证席。默认 `author` 配对 `verifier`，命名席 `<seat>` 配对 `verifier-<seat>`。复核工作目录继承被审交付，可通过既有的显式绑定指定恢复目录。自动选人仅在复核席没有在途执行时重绑。交卷后，只要对应复核席无在途复核，立即晋升 `Verify`，不等待其他使用独立复核席的交付。`--distinct` 按模型血统（`family`）核验 verifier seat 与所审 author：允许不同血统配对（含 `santi` 下不同 `family`，如 `mimo` 配 `deepseek` 或 `kimi`），并拒绝跨入口同源血统（如 `santi` 的 `gpt`/`gemini`/`claude`/`grok` 分别与 `codex`/`agy:gemini-*`/`agy:claude-*`/`claude`/`grok` 视为同源）。

每次变更或结清都核验当前 Binding；已替换 worker 的延迟请求不得更改席位。验证必须绑定具体 artifact、author worker 与 Binding，角色切换也不得自审。Provisioning 失败须记录 stale Binding、failed observation 并唤醒协调者。拒绝验证时自动 `Repair` 受 Formation 的 `--repairs` 限制（默认 `1`，`0` 表示首次拒绝即升级）；达到上限后发 `@coordinator` escalation，不自动再建 Repair，人工 `obligation assign --duty repair` 仍可用。Verify prompt 以任务、验收、声明边界和仓库门禁为审查范围，不因范围外建议阻止批准。

发布 Post 推进板 sequence（以 `#<sequence>` 表示）。空闲 worker 仅由义务分派或恢复唤醒。Cursor 仅由读者明确确认推进。历史 `read --formation <ID> --sequence <REF>`、`usage` 与 `mount read` 必须只读，不改变账本、revision、cursor 或 seat activity；未知 Formation 的 `usage --formation` 报缺失。`mount read` 只匹配 Origin 三项均相同的 Formation，禁止泄露无 Origin 的旧记录或其他 Origin，并将分页与 cursor token 绑定请求 Origin。

Post、委托、回复、验收与阻塞理由等协作输入的正文每项最多 1024 UTF-8 字节。长文经 `hanlin material` 保存，再用 `[[material:name]]` 引用最新修订或用 `[[material:name@3]]` 固定修订。显式引用须在当前 Formation 内可解析，超限或无效引用在投递前拒绝。创建和修订材料不产生 Post、不推进 Cursor、不唤醒席位。需要注意或回复时使用既有 mention 与 Decide。材料可读不证明席位已消费或遵循。

活动 Obligation 唤醒空闲席位；对忙碌 worker 的新鲜 `@seat` 提及使用 `busy_append`。`post --mention <seat> --reply` 原子建立 `Decide` obligation，不触发 verifier 晋升；无论目标忙闲均分派，空闲时唤醒、运行中 steer。提交 Decide 时，若未显式给出 Post，则关联该 Binding 已发布的回复，或在同一事务中发布答案并结清责任。

席位需停手等待裁决时，先用 `post --mention coordinator` 发帖，再在本轮执行 `hanlin obligation block --obligation <ID> --binding <BINDING> --reason "<摘要>" [--post <SEQ>]`。只有当前活跃 Binding 可将 `Pending` 义务置为 `Blocked`。当前轮次结束后，守护进程保留热会话，Caller 收到 `attention`，`status` 展示挂起义务及原因。无其他在途工作时，`wait --settled` 返回待裁决状态。其他作者发帖提及该席位会恢复原义务，并将回帖交给同一热会话。席位仅发请示帖便结束轮次时，首轮提醒会给出显式挂起和结清命令。

记录 Post 与 Obligation 只证明协作意图；pipe 写入、输入回显或 backend `queued` 均不证明模型已消费。活动 turn 的 obligation 持久标记为 `inflight`；serve 重启或断连导致消费结果未确认时，将 Binding 标为 `stale`、观察记为 `unknown`，停止盲目重试，并让 `wait --settled` 可见地解除阻塞。初始 author Binding 遇到确定性运行失败时，仅在 Implement 仍待结且无 artifact 或 verdict、Formation 尚无 Post、派发前后 Git 工作树均干净且分支与 HEAD 一致时，允许换到健康的不同血统候选一次。关闭的 Formation 拒绝 `publish`、`assign`、`bind`、`submit`、`judge`；Obligation 的 `against` 不得跨 Formation。

Hanlin 使用操作者现有订阅凭据，禁止厂商多代理功能，并强制单叶 session。Concord 独占 Git worktree、Claims、Boundaries 与 Issue 执行；Plumb 和 Ectropy 独占仓库与构建门禁；Runseal 独占外部凭据。Hanlin 只传递不透明 scope path，不建影子 clone、第二份 Issue ledger 或环境凭据库。

同一账本收到可信的 agy ACP 个人额度耗尽证据后，后续派发按请求模型与本机配置目录上下文跨编队、跨模板避让。候补仍须满足原 Tier、模板健康、显式 vendor 或 pin 及 distinct 约束。`seat bind` 的临时约束随本次 Binding 保存，不覆盖 Seat 的部署配置。没有合格候选时报告阻塞及重试依据。到上游预计重置时间后，按需仅允许一次并发试用，确认恢复后再回到轮询。缺少可靠时间时按 5 至 60 分钟的本地退避策略安排试用。通过 `hanlin status --formation <ID> --json` 的 `supply_events` 追溯选择、跳过与恢复。

### 显式改派

读取 `status` 确认原义务和当前 Binding。用 `obligation reassign --obligation ID --binding ID --vendor VENDOR --preview` 或 `--pin VENDOR:MODEL[@EFFORT]` 预览。预览给出实际候选、原限制及最近送达、工作目录和确认凭据，保持账本只读。确认前核对旧回执、工作区和已交材料。协调者用相同参数将 `--preview` 改为 `--confirm TOKEN`，原子替换 Binding 并在席位配置固定该候选，守护进程重启后继续采用。守护进程停机时由协调者按原配置恢复 `serve`。

需改派的义务必须仍待结，且同席无其他未结义务。旧 Binding、工作树、履职状态或候选发生变化时须重做预览。送达未知或旧轮次仍在途时拒绝改派，先回读后端及工作区证据。复核保留原产物、档位、角色和异源要求。确认不另建义务，不更改全局模板。重复确认返回原回执，`status` 的 `reassignments` 可查历史。被替换 Binding 的迟到写入仍按原绑定规则拒绝。

在途派发只接受其登记之后的同义务终止回执。旧账本缺少可对应的派发证据时保持未知。Git 工作树检查覆盖分支、HEAD、暂存状态和 Git 可见的变更内容，确认以当次取样为准。

Scout Binding 拒绝显式改派。父 Binding 有未结调研时，先结清调研或由协调者用 `formation assist --takeover` 接管，再预览父义务的改派。

### 供给与验收回看

用 `hanlin formation supply --id ID` 检查实际绑定。每次新绑定只计一次，席位复用不增加样本。自主选择比例的分母只纳入有选择依据的已选绑定，分子为其中最终没有 vendor 或 pin 限制的绑定。结合约束来源与合格候选数判断选择余地。限额后放宽与从未限定应分开看。旧记录缺证及未选中供给单列，不能按当前模板重建历史。

在 `usage` 中按厂商或档位查看整链质量时，以原始 Implement 交卷时可证的 Binding 归属。缺证保留在总计，后续换绑、复核和返修不改变原始归属。各回合仍按当次 Binding 计量。区分委派时的复核配置与实际裁决路径，观察有独立验证证据的交付数。首次通过率不能替代独立验证覆盖率。

### Tier calibration

Template 区分任务领域，Tier 表示任务所需能力，Role 表示本次职责。同一模板的同档席位共用候选池，不按职责分池，也不通过候选顺序预设作者与复核分工。需要异源复核时使用 `--distinct`。该档无合格供给时显式报缺，保持任务所需档位不变。

`light` 是低成本供给的初始观察档。选用在该领域有可核验轻任务表现的候选，在低风险、验收明确的任务中积累履职证据。准入不要求预先集齐各职责样本。评估成本时区分订阅额度与按量计价，不能仅凭厂商内的型号排序判断成本。

定级向下取整，收回缺乏支撑的高档。按实际模型、推理强度、场景和可比任务难度记录履职，区分调研、实现与复核的证据。单一职责的通过记录不能替代其他职责的升档证据。

当前档累计约 50 轮有效履职且未暴露明显认知缺陷时，即可升一档。约 50 轮是观察尺度，不按计数自动晋升。只计有独立判断或实质执行的工作，剔除机械回复、空回合、重复提醒和同一问题连续试错的重复计数。升降档后重新积累当前档证据。禁止用高档生产任务试错，升档不扩大授权，使用 `leader` 仍须独立授权。

一次确凿且明显超出当前档容忍范围的认知缺陷即可立即降档，`light` 仍不能胜任则暂停。典型缺陷包括无视明确约束、反复遗忘已确认裁决、在充分反证下坚持错误结论、缺乏本档基本推理、虚报成功或伪造证据，以及无信息增量且不能自行停止的重复试错。合理探索失败、技术分歧和普通工程缺陷需按实质判断。

供应商故障、额度、运行时中断、环境异常和委托歧义单独记录。可先避让故障供给，认知降档须有独立证据。样本不足、混杂或无法归因时不升档，归因或升降档拿不准时保留现场，携原始证据交自然人裁决。

## Non-goals

- 接管或桥接 `agy`、`codex`、`claude`、`grok` 内启动的厂商 swarm。
- 在自包含 cold-start closure 时依赖 `Stim`、`Posta` 或 `Legatio` 的 runtime 启动服务。
- 替代事件驱动单 Issue 流水线 `Foundry` 或 Issue/worktree 控制面 `Concord`。
- 提供多主机分布式调度或环境级凭据存储。

## Authorities

GitHub Project `Hanlin · Steady-state & Leverage`（`PerishLab/24`）负责当前活跃领域规划，`Hanlin · Cold-start`（`PerishLab/15`）保留为冷启动一期基线归档；`PerishLab/hanlin` Issues 与 pull requests 记录有界工作、决策、探测证据和验收。代码、Claims、Boundaries 归 Concord 管理的 Space。Hanlin 本地账本 `ledger.json`、`ledger.lock`、`serve-<formation>.lock` 位于 `--home` 或 `HANLIN_HOME` 指定目录；默认 `plumb::config::data("hanlin")`（Linux/macOS 为 `~/.hanlin`，Windows 为 `%LOCALAPPDATA%\hanlin`）。Harness transcript 留在各 vendor CLI 自有状态目录。

产品配置及发布目标以 `plumb.toml` 为准；主要实现位于 `crates/lib`、`crates/cli`。CLI 命令与参数以 `hanlin <command> --help` 为准，尤其 `hanlin skill --help` 管理 hosted agent seats。

## Verification

仓库基线与每项变更须通过 `plumb doctor .`、`ectropy .`、`plumb guard`、`cargo fmt --all --check`、`cargo clippy --locked --workspace --all-targets -- -D warnings` 和 `cargo test --locked --workspace`。文档骨架须为行首单一 H1、按序恰有七个规定 H2、各节非空；交付时记录实际命令与结果，不得推断或伪造证据。

## Exit

- **Retire**：若异构编码 CLI 上单一开放本地协议已在个人订阅下、无厂商锁定地提供共享责任追踪、单调席位交接、模板负载调度及 `unknown` 安全的断连可见性，则退役 Hanlin。
- **Split**：自包含 cold-start closure 经真实负载稳定后，通过明确的边界变更 Issue 评估将通用消息/cursor 能力拆至 `Stim`/`Posta`，或将单 session 执行控制拆至 `Legatio`。
