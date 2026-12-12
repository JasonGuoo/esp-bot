# 小呆在后台忙时仍能接话、按停

本轮范围为 [#36](https://github.com/JasonGuoo/esp-bot/issues/36) 的一部分。Mac 保持现有 TaskService、OpenCode 和播放回执协议。S31 固件、半双工默认值、音量和触摸防抖均未改动。

## 用户能遇到的情况

- 让小呆同时办两件事，又问一个问题。三个 OpenCode 执行名额中，后台至多占两个。额外任务等待时不持有对话锁，沿用任务取消和超时。普通对话仍按原有路由走。多个前台请求仍可能竞争名额。
- Mac 正在等任务库、合成长结果或提交播放回执时按停。回答生产者负责查询与合成，连接保留打断权。分段回执交给有界存储工作线程，原租约提交成功后才允许进入下一段。停止后迟到的完成不能给新租约放行。S31 在发出末段完成回执后即可开始下一轮收音，提交新问题仍需上一段结算完成。
- 听完 A 的摘要后说「好」或「不用了」。只在当前会话已确认的交付 ID、交付版本、结果版本、家庭、成员可见性和有效期一致时处理。B 的摘要保持原样。「不要糖」「讲个完整的故事」都属于新话题。识别采用有限短答集合，未覆盖所有口语表达。
- 最初将失败回执和释放拆开时，已有用例 `a_failed_lead_does_not_stay_offered` 抓到设备已收到失败应答而任务仍处于 offered 的窗口。现在整段失败和匹配租约、播放 ID 的恢复待播在同一事务内提交。仅图片不可用不会释放整段。

## 参考与适配

| 实现依据 | 采用的部分与限制 |
| --- | --- |
| [Tokio select 教程](https://tokio.rs/tokio/tutorial/select) 和 [spawn_blocking](https://docs.rs/tokio/latest/tokio/task/fn.spawn_blocking.html)，锁定 1.54.1 | 被选分支内等待会挡住同循环其他事件。已经开始的阻塞调用不能靠 abort 停止，复用项目的存储并发上限和超时，返回时再核对租约。 |
| [SQLite UPDATE](https://www.sqlite.org/lang_update.html)，rusqlite 0.41.1 | 在事务中带条件更新，限于当前版本或本次尝试。保留 busy timeout，连接不在本轮改造的几处等待它。 |
| [Pipecat FrameProcessor 源码](https://github.com/pipecat-ai/pipecat/blob/main/src/pipecat/processors/frame_processor.py) 及[既有调研](specs/responsive-assistant/research.md) | 本次复核 main 的系统帧优先处理。旧调研固定在 b1256409，未重新取得该版本。优先级无法抢占当前同步写库，本项目保留有界执行和本地撤销。 |
| [XiaoZhi application.cc](https://github.com/78/xiaozhi-esp32/blob/64fce182127080bcb7854c13206dc37a60ccd217/main/application.cc#L997) 和[本机固件](../firmware/components/brain_link/brain_secure.c) | 参考本地中断和状态切换。这里用 S31 的 WAIT_NEXT、租约和硬件回执约束交付，未启用声学插话。 |

## 复跑与边界

见 [BOT-133 至 BOT-135](../tests/regression/SCENARIOS.md)、[ResponsiveDelivery](../formal/tla/macos/ResponsiveDelivery/ResponsiveDelivery.tla) 和同目录的三个反例配置。分别故意引入跨任务结算、停止等待工作返回、重启后接受旧结果。运行 `./tools/check-tla-twins.sh macos/ResponsiveDelivery` 和 `./tools/check-functional-regression.sh`。本机 TLS 故障注入有 400 ms 超时断言，用于检出被秒级等待阻塞的回归。不能从中推算实板延迟分位数。

真实 Luna 的独立模拟器剧本 `live_family_moon_ferry` 共 11 轮，模型记得改口后的蓝袜子船票和三个喷嚏。首轮完整文本耗时 10.16 秒，其余十轮 1.40 至 3.90 秒。该剧本用文字输入和模拟器显示，未测首音、麦克风或扬声器。

仍有同步存储路径，包括派发前校验、单项显示和音频回执、已听结果归档。下一轮要给这些路径分别注入锁等待，量短回应和第一句内容的实板首音，长时间交错执行提交、取消、换轮和断线。模型中的任务为有限抽象，容量、实际 TLS 和固件状态迁移由实现回归另外检查。

## 本次验收

- 本机完整门禁最终 10 组通过，107 个自动场景通过，30 个验收项和 2 个暂缓项未在门禁内执行。包括 302 个服务端测试、26 个孪生及关联回归、三个预期反例、控制台和 IDF 构建。另做了签名 release 构建和 codesign 严格校验。重复测试发现启动 Python 的耗时会使固定等待 1.5 秒的假设失效，测试改等就绪通知，停止断言仍为 400 ms。
- 最终三类本机 TLS 测试各 20 次。按停到收到服务应答的样本 p95 分别为提交问题遇到锁库 0.52 ms、展开合成挂起 0.43 ms、分段回执写入遇锁 0.36 ms。第一类从提交问题前开始计时。这里是回环连接，双任务用真实持久队列和挂起的任务替身，未压测两个真实云任务。
- 独立启动签名版 0.2.3，S31 已连接。USB 调试指令进入监听分别约 150、1665 ms，监听中停止到 Mac 日志出现 idle 分别约 69、43 ms。两轮间隔至少 1.7 秒。数据含 USB 传输和日志观测，样本仅两次，未测试正在播放时的声学打断。
- 合成完整唤醒词一次，8 秒内未见监听。另一次 USB 激活后，问题素材 3316 ms，网关从 listening 到 device.turn.started 只有 1475 ms。返回 audio_too_quiet，约 92 ms 后再进 listening，无进一步输入约 60 秒后自动回到 idle。首问、追问和告别未通过整链验收。不能仅凭服务端时间推断板端 VAD 截断或声学阈值问题。下一步先对齐合成音实际开始、麦克风就绪、VAD、上行帧数与提交时间，再决定是否修改收音逻辑。
