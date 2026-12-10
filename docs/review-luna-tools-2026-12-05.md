# Luna 原生工具与小呆语义控制（2026-12-05）

用户要求移除“禁止调用工具”，让 Luna 以小呆的身份理解问题、聊天与执行意图。此次复用现有 Codex app-server 的原生网页搜索和动态工具协议，没有另建搜索代理或 Agent 框架。

## 接入与边界

- 原 `CODEX_EXTRA` 工具禁令已删除。Luna 收到小呆身份、当前输入来源、当前设备能力、上下文及工具回执规则。
- 默认 `codex-only`，搜索不再被关键词预路由到缺少供应商凭据的 OpenCode。显式 `dual` / `http-only` 兼容模式仍保留。原生工具开始即锁定该轮 Luna；工具已执行后上游失败时返回部分结果，不转交另一模型重做操作。
- 注册 `xiaodai_control`：时间、能力与提醒查询，一次性提醒创建/取消，以及当前设备状态、音量、休眠和结束交谈。语义由模型理解，宿主验证参数、会话、来源、策略和回执；声纹候选不授权。打印、图像、文件、媒体和长任务仍语义转交既有 OpenCode。
- native tool 参数不能指定任意设备、网络配置、权限或电机。Luna 进程使用只读沙箱；设备操作通过认证会话的宿主执行器完成。
- 移除 MultiNet 的 `wan an` 固定休眠词，避免把故事中的“晚安”当作命令。新固件协商 `device_control_version=1`，只接受当前 runtime token 的休眠事件。休眠结束收音和输出，保留本地完整关键词识别；旧事件不能关闭新会话。
- 检索事件与模型引用文本保留在本轮详情，引用卡是静态文本，不自动加载网页。朗读链接名称，避免句子拆分把 URL 念成碎片。工具完成不证明每个事实正确。

## 官方依据

先检查本机 Codex 0.170.0 `app-server generate-json-schema --experimental` 的实际协议：`ThreadStartParams.dynamicTools`、`item/tool/call` 与对应 contentItems 回执，以及 `webSearch` item 事件。对照 [app-server 官方文档](https://learn.chatgpt.com/docs/app-server) 与 [配置参考](https://learn.chatgpt.com/docs/config-file/config-reference)。没有修改用户全局 Codex 配置。

固件沿用 [Espressif S31 MultiNet 官方接口](https://docs.espressif.com/projects/esp-sr/en/latest/esp32s31/speech_command_recognition/README.html)。这仍是完整短语的命令识别；没有新增或声称已部署专用 WakeNet 模型。

## 可重复验证

`./tools/sim-bot intents`：隔离家庭、真实 Luna 与原生搜索，20 回合。覆盖身份、能力询问、词义、官方搜索、来源追问、引用/故事、否定、假设、承接上文休眠、再交谈、天气检索、不存在的电机、间接提醒、查询、故事中的取消、实际取消、信息缺失和道别。

第三次运行 20/20 自动动作与副作用检查通过，3 个检索 completed 事件。整轮耗时中位 3151.5 ms，范围 1602–10765 ms；这是文字输入到完整结果，**不是声音首响应或实板延迟**。提醒实际写入隔离 SQLite 并取消；对照反例未发生副作用。前两轮分别 15 回合，保留了身份表述、URL 断句和日期问题，修正后重测。

事实审阅仍有边界：ESP-SR 回答在追问时澄清 README 的 300 条与特定平台文档的 200 条差异；天气具体温度未获得独立的动态页面数据核验，不据工具成功判为事实验收通过。模型的自然回答允许不同措辞，不以唯一标准答案作测试。

实现回归覆盖连续五轮独立工具回执（修正了全局事件键冲突）、真实 native tool 传输、参数/设备范围、取消与替换会话、提醒幂等及时间边界、已执行后上游失败、检索抢答、链接跨输出块、TLS 网关到正式 C runtime 的休眠/再唤醒。`SleepControl` 新孪生保留缺少 token 检查时的反例；`CapabilityExecution` 和 `SemanticBuffers` 复用原状态语义并补充关联实现检查。所有模型的有限边界不代表声学验收。

本次私有日志：`~/Library/Caches/esp-bot/intent-20261205/`，真实模型逐轮报告位于该目录日志首行指向的 `~/Library/Caches/esp-bot/intents/run.*`。不提交家庭库、音频、凭据或模型文件。

## 验收状态

最终完整入口 `./tools/check-functional-regression.sh` 通过（报告 `20261205T130313Z-jme77bbt`）：91 个自动场景通过、31 个独立验收/暂缓项 not_run；235 个 Server、94 个 core、27 个固件程序、54 个 Python、6 个 console、23 个 suite 自测及 3 个配置检查通过；21 个 TLA+ 模型、控制台构建、真实 S31 IDF 构建通过。没有 GitHub CI。真实 Luna 的 20 回合是前述独立运行，不把全套 ignored 验收标为通过。

已完成第一轮真实 S31 语音：语音唤醒首次成功；检索有实际原生搜索事件、扬声器播放完成并回到监听；故事引用未休眠，USB 屏幕显示自然的故事续写；查询时间和假设讨论也完成播放及追问。随后两次声学唤醒未成功，明确使用 USB 激活隔离测试，不能记作声学通过。

第一轮发现真实协议缺陷：Luna 正确提出两次休眠，但控制 RPC 确认没有 `presentation_pending:true`，固件把确认当作普通 `REPLY_DONE`，提前废除 token，最终只回到 idle。已修正 Server 的确认格式，并在网关回归及 SleepControl 孪生保留反例；最终 App 的直接休眠和上下文休眠实板复测见下段。生产家庭历史留存关闭，未改动该偏好；语音内容未从数据库恢复，实际语义以工具回执、屏幕观察及隔离真实模型测试分别记录。

最终 App 本机 release 打包与签名验证通过，安装到 `~/Xiaodai_Server/ESP Bot Server.app`，网关重新监听 7443，配置文件哈希未变。可执行文件 SHA-256：`8594dde13053ab901d423112a57b267e8aa71e76448a0db3999908a518d9d891`。固件仅更新应用分区，写入哈希校验通过，应用 SHA-256：`81df3cbccd014d9f70defa1824cd53fae6728e6ecd12db74070683e6a066e5c1`。配网、模型/数据分区未刷写，设备音量仍为 38，AEC/barge-in 仍关闭。

最终包复测：一次语音激活后的提问发生 `audio_too_quiet`，没有有效输入到达 Luna，保留为失败。随后明确 USB 激活并等待 `ready=(mic:1 link:1)`，用 Tingting 清晰合成输入分别验证直接休眠与上下文休眠。直接请求后设备确实进入 `sleeping`；初版私有验收脚本只等了 4 秒，短于休眠状态日志的 15 秒间隔，产生假阴性，原记录未覆盖。延长观察并精确筛选 runtime 日志后，假设讨论正常回答并继续监听，接着“执行刚才解释的休息动作”触发真实 `sleeping conversation=none wake=1 audio=1 camera=0`。USB 屏幕预览为黑色；这是渲染画面与设备状态，不是物理背光测量。

搜索/故事/时间的实板证据来自同轮前一安装包（可执行文件 `7735678b8df2fc69f75a0ee1ee8e82a08a49d3571c0adc199d43864f9853d2f5`）；最终包只修正控制确认的 pending 标志，未改变这些路径。当前最终包已重新运行全部本机门禁并实板复测上述受影响控制路径。控制复测的 USB 激活不算语音唤醒通过。

私有实板记录分别在 `intent-20261205/board/` 和 `intent-20261205/board-wire-retry/`；后者 `contextual-acceptance.json` 保留正常解释、继续监听、上下文控制及实际睡眠状态。测试结束停止串口预览、自动播放，Mac 输出音量恢复约 0.13，设备保持安静休眠。此前关于 AEC、播报中打断和睡眠声学唤醒的不稳定结论仍有效，不能用本次语义与协议测试将它们标为修复。
