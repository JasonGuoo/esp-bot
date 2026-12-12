# 小呆收音与首声复测 · 2026-12-12

本页接续[前几轮实测](review-speech-2026-12-12.md)和[后台任务与打断记录](review-responsive-2026-12-12.md)。旧记录中 b1abc99d / 9409f04d 是这次的对照组。下面区分参考源码、实现回归和实物观察。

## 查阅依据与适用范围

- 阅读乐鑫 [AFE 文档](https://docs.espressif.com/projects/esp-sr/en/latest/esp32s3/audio_front_end/README.html)、ESP-Skainet 97885d4 的 [AFE 示例](https://github.com/espressif/esp-skainet/blob/97885d425d951b41a50747e2c33743d0e233a3e3/examples/wake_word_detection/afe/main/main.c)和 [VAD 示例](https://github.com/espressif/esp-skainet/blob/97885d425d951b41a50747e2c33743d0e233a3e3/examples/voice_activity_detection/main/main.c)。示例分开 feed / fetch，检查 fetch 失败，先消费 vad_cache 再处理语音。示例最短语音 128 ms、噪声 1000 ms。文档示例面向 S3，实装是 IDF 6.1、ESP-SR 2.6.1 的 S31 WebRTC VAD。保留项目已有的授权缓存和 AFE 正常 END，不叠加第二份预录，不在被动唤醒阶段上传或保存语音。
- 对照 [py-webrtcvad 2.0.10](https://github.com/wiseman/py-webrtcvad/blob/2.0.10/example.py) 用滑窗内超过九成帧投票、[LiveKit Silero](https://github.com/livekit/agents/blob/main/livekit-plugins/livekit-plugins-silero/livekit/plugins/silero/vad.py) 对起止分别计时并保留起音。只移植计数思想，板上复用增益前能量，不新增推理器。参考 [XiaoZhi 64fce18](https://github.com/78/xiaozhi-esp32/blob/64fce182127080bcb7854c13206dc37a60ccd217/main/audio/audio_service.cc) 区分队列清空与在途音频，保留本机播放代次和硬件回执。
- 对照 [Qwen3-TTS 说明](https://github.com/QwenLM/Qwen3-TTS#custom-voice)及[官方 12 Hz CustomVoice 示例](https://github.com/QwenLM/Qwen3-TTS/blob/main/examples/test_model_12hz_custom_voice.py)的语言、音色与指令。实装检查 [MLX Audio 0.6.8](https://github.com/Blaizzy/mlx-audio/blob/v0.6.8/mlx_audio/tts/models/qwen3_tts/qwen3_tts.py) 增量解码和结束清理，另对照 [LiveKit StreamAdapter](https://github.com/livekit/agents/blob/main/livekit-agents/livekit/agents/tts/stream_adapter.py) 的逐句合成、结束刷新与取消。本机机器人音色仍须完整 WAV 才能做 rubberband 处理、长度校验与分段交付。保留整句，避免在逗号或字数处硬切。
- 第二次调整前，复核 Codex CLI 0.170.0 [官方服务说明](https://github.com/openai/codex/blob/rust-v0.170.0/codex-rs/app-server/README.md)、[thread](https://github.com/openai/codex/blob/rust-v0.170.0/codex-rs/app-server-protocol/src/protocol/v2/thread.rs) 和 [turn](https://github.com/openai/codex/blob/rust-v0.170.0/codex-rs/app-server-protocol/src/protocol/v2/turn.rs) 类型。线程建立时传 developerInstructions，每轮传 input，打断以 threadId 和 turnId 绑定。对照 [OpenAI 语音示例](https://github.com/openai/openai-realtime-agents/blob/main/src/app/agentConfigs/simpleHandoff.ts) 的工具分工和 [LiveKit 基础语音示例](https://github.com/livekit/agents/blob/main/examples/voice_agents/basic_agent.py) 的简洁口语和单轮指示。项目 core.rs 选择全量或增量上下文，保留同一条用户输入、工具权限和取消协议。以上 main 分支均按 12 月 12 日读取。

## 从故障到改动

1. AFE 持续给出 speech 时，旧实现遇到一次 10 ms 短响就重等 960 ms。现在按实际收到的 96 个 10 ms 块统计。非安静块最多 9 个，最近 160 ms 不足 3 个，当前块安静且残余块无声音，才允许补发 END。轻声从 −48 dBFS 起计入，起音则要求 160 ms 中至少 60 ms 达 −42 dBFS，之前为 40 ms。权限失效清空历史，保留补充话语、同轮续说和提交等待。极轻或极短语音可能漏起音，持续较响的背景声仍可能延后结束。
2. 已授权的慢轮应声最早为提交后 300 ms，仍受会话开始 2 秒保护、20 秒冷却及首个 token 抑制。先选有缓存且有上下文关联的短句，优先不超过 1600 ms，相关长句可作后备。应声不代表正文完成。
3. 第一版仅在全局提示中要求简短开头，实板上仍有两次常识题搜索并生成长句。第二版将要求移到需要朗读的每轮全量和增量上下文末尾，普通常识直接答，核实、时效、风险和不确定性仍按工具规则处理。以独立短句先给答案，不改文字轮次和模型路由。提示不能强制模型遵守。

### 本机语音合成耗时

Mac 本地 Qwen3-TTS 1.7B，首次加载 4.264 秒，随后第一次合成“嗯，我在。”耗时 3.891 秒。下表为热运行单次秒数，含机器人音效的完整生成与首个解码块分列。

| 字数 | 首块 | 整段 | 音频时长 | 改用 1.6 秒块的整段耗时 | 非流式整段耗时 |
|---:|---:|---:|---:|---:|---:|
| 9 | 0.173 | 0.985 | 2.33 | 1.050 | 0.958 |
| 23 | 0.154 | 2.438 | 6.49 | 2.293 | 2.334 |
| 49 | 0.170 | 4.081 | 11.29 | 3.873 | 3.922 |

首块出现尚不能直接由设备播放。更改解码间隔的收益有限，保留现有解码和声效。

## 上板与正式服务

S31-Korvo-1 V1.1 只更新应用分区，esptool 报 Hash of data verified。加载的镜像 SHA-256 为 `ac5ca9f99a2f693fba0e9c568907a89f716c3675ae6f15a01b091a309bcd21ed`，分区余 16576 字节。配对和模型分区保留。Mac 用独立发布缓存绕开旧动态库加载问题，应用本地签名校验通过，未做公证。服务空闲且活动任务为零时正常退出、替换并重启。最终安装的可执行文件 SHA-256 为 `bcbfcba09b825781d63a4ca04a6f061f305ea0bad117b4c72aba42eca886332b`。旧版本备份分别位于 ~/workspace/temp/esp-bot/installed-backup.KG9cGy0M 和 ~/workspace/temp/esp-bot/installed-backup.wzXw6vls。

测试保持 Mac 输出 44%、小呆 38。Tingting 190 字速通过 Mac 扬声器进 S31 麦克风，使用真实识别、推理和合成。受控问答通过 USB wake 激活，单独测完整唤醒词。证据在 ~/workspace/temp/esp-bot/speech-1212 对应组目录。只截取答复字幕，未保存相机帧。

| 同一题目 | 旧版正文 | 仅全局提示版正文 | 最终版正文 | 最终版首个声音 | 最终版板端判停到正文 |
|---|---:|---:|---:|---:|---:|
| 请告诉我，停 550 ms，再说树叶为什么是绿色的 | 7.488 | 12.331 | 2.714 | 0.562 | 3.074 |
| 企鹅为什么不怕冷，用两句话解释 | 7.051 | 5.706 | 5.645 | 1.423 | 5.678 |
| 北极熊和企鹅平时能见到面吗 | 9.778 | 12.051 | 2.518 | 2.518 | 2.687 |

单位秒。最后一列使用设备单调时钟的 device_vad_end_to_write_ms，其余列用 Mac 的 afplay 返回至硬件 started 回报。播放器退出包含尾静音和调度，可能晚于设备 END。第一、二问的首个声音为等待应声，第三问直接播正文。各版本每题一个成功样本，模型、缓存和背景声不受控，不能推算分位数或将提速完全归因于提示。

- 旧版见 tailquiet-driu7z0m、tailpair-eg2g23f0。中间版 e1197869 的 tailwin-jy192j9v 第一问在测试音开始前 301 ms 已起音，首问与第三问都有搜索事件。均正常结束。此前拖住的两次噪声没有录音，无法逐帧重放。
- 最终版 tailstable-kv8gqsgk 三问均只有一次 START、END 和提交，分别 400、446、378 帧。板端提交到正文 2872、5476、2485 ms。均未见搜索，六段正文全部完成，回到监听。USB 屏幕 lcd-26、32、38 分别显示「叶绿素让树叶显得绿。」「企鹅有厚厚的羽毛和脂肪保暖。」「平时见不到。」随后说「今天先聊到这儿，拜拜」，小呆自行回到 idle，没有发 stop。
- tailnoise-dfpvscvc 分开启动播放器，END 太早，不能作为噪声试验。tailnoise2-5z8yku7g 改为同一 16 kHz 单声道文件，先等 4 秒，再播去尾静音的「一加一等于几」，紧接 25 次每 120 ms 一次、持续 10 ms 的加窗随机噪声。播放开始后 2183 ms 观察到 END，2384 ms 提交 253 帧，4894 ms 播放器退出。板端 END 到正文 4429 ms，答完再次监听。没有测量每个脉冲在麦克风输入处的能量，不能据此断言板端一定触发了兜底分支，该分支由 C 用例确定。
- tailcut2-6slvx1pl 完整唤醒词未命中，tailcut2b-1l1r7q00 第二次成功。故事正文开始 476 ms 后 USB stop，先有 unconfirmed，311 ms 收到 cancelled，313 ms 回到 idle。再次激活后 200 ms 麦克风就绪，未恢复旧故事。故事一轮板端 END 到正文 5842 ms，Mac 播放器返回到正文回报 7104 ms。串口出现 audio submitted 的时间包含传输等待，不能当作实际封口时间。
- tailrecover-auusyb9a 按停后另开会话问一加一，设备 END 到正文 3110 ms。lcd-55 显示「一加一等于二。」播完后不再发声，重新监听 60022 ms 后板端自行回到 idle。再激活 213 ms 后麦克风就绪，按停 32 ms 后空闲。
- tailstable2-fd6w3q84 再用完整唤醒词成功，连续问「为什么冬天能看见呼出的白气」「那夏天为什么看不见呢」，各提交一次，394 和 311 帧。第一问仍触发搜索，Mac 播放器返回到应声 667 ms，到正文 9033 ms。板端 END 到正文分别为 9316 和 3570 ms。只获得第二问的 lcd-64 字幕「因为暖空气留得住水汽。」两轮都完整播完，明确道别后自动退出。最终版完整唤醒词合计三次命中两次，样本不足以推算准确率。

## 回归和未决项

- [BOT-08 和 VOI-05](../tests/regression/SCENARIOS.md) 对应 C、Rust、Python 实现用例。运行 `./tools/check-tla-twins.sh firmware/ListeningGate` 和 `./tools/check-tla-twins.sh macos/ReplyTiming`。ListeningGate 以两步抽象窗口，NoiseReset.cfg 保留旧规则下反复短响无法结束的反例。精确阈值、非整块输入与清空由 [C 测试](../firmware/components/bot_audio/tests/test_followup_vad.c) 检查。ReplyTiming 覆盖应声和正文交付的时序，逐轮提示不改变状态迁移，是否真正简短用实板及模型另验。
- `./tools/check-functional-regression.sh` 最终报告 ~/workspace/temp/esp-bot/regression/20261212T103851Z-p6nw1emu/report.md。107 个场景通过、32 个未运行。固件 28、配置 3、服务 306、core 105、Python 58、控制台 8、套件 23、TLA+ 27 个检查通过，控制台与 IDF 构建通过。未使用 GitHub CI。
- 保留失败报告 20261212T103619Z-gwefacbb。同版服务全测通过，但 CapabilityExecution 组内重复运行 unknown_operations_reconcile_domain_evidence_without_resubmission 时有一次返回 Failed，期望 Applied。日志未输出失败原因。未修改提醒逻辑或放宽断言，单项重跑 10 次和同组 18 项重跑 3 轮均通过，完整重跑亦通过。偶发失败根因未明。
- 本次实测仅覆盖一台 S31、一种合成声线和当前房间。设备首次写入及播完回执不代表真人听感。未验证远场、不同真人、持续大噪声、长时间负载、并行真实任务或免手声学打断。保持半双工及 AEC 默认关闭。搜索和长句仍会拖慢正文，等待语也可能长于 1.6 秒。本次结束时预览关闭，串口释放，服务已连接，小呆空闲。

## 后续迭代 · 搜索、等待语和小包传输

上一组冬天白气的 9316 ms 是板端时钟结果。分解同一轮的 Mac 日志，从 device.turn.started 到搜索开始 1810 ms，搜索阶段 3023 ms，搜索结束到第一句 2163 ms，第一句到硬件 started 回报 2127 ms。后者含合成、展现准备、板端显示与音频握手和网络时间，不能全算成 TTS。在同一版本的两组明确告别中，等待语还会抢先播放。上述现象分别作为这次的延迟对照和错误提示反例。

### 依据和修改

- 查看 [OpenAI 延迟优化指南](https://developers.openai.com/api/docs/guides/latency-optimization/)、[Codex 0.170.0 搜索模式源码](https://github.com/openai/codex/blob/rust-v0.170.0/codex-rs/core/src/config/mod.rs)、[OpenAI 语音示例](https://github.com/openai/openai-realtime-agents/blob/main/src/app/agentConfigs/simpleHandoff.ts)以及 [LiveKit 语音会话](https://github.com/livekit/agents/blob/main/livekit-agents/livekit/agents/voice/agent_activity.py)。配置决定工具是否可用，实际是否调用仍由 Luna 决定。把原理讲解与事实查证的成对示例放进稳定的线程指令，去掉工具列表末尾重复的搜索提示。显式查证、时效、重要风险和没有把握的事实仍须核实。不增加分类模型的往返，不关闭搜索，也不在确认用户说完前执行有副作用的操作。
- 对照 [Tokio 1.54.1 源码和示例](https://github.com/tokio-rs/tokio/blob/tokio-1.54.1/tokio/src/net/tcp/stream.rs#L1173-L1195)、[Axum 0.8.9 服务端 tap_io](https://docs.rs/axum/0.8.9/src/axum/serve/listener.rs.html)、[tokio-tungstenite 0.24.0](https://github.com/snapview/tokio-tungstenite/blob/v0.24.0/src/connect.rs) 和乐鑫 [TCP 客户端](https://github.com/espressif/esp-idf/blob/master/examples/protocols/sockets/tcp_client/main/tcp_client_v4.c)、[服务端](https://github.com/espressif/esp-idf/blob/master/examples/protocols/sockets/tcp_server/main/tcp_server.c) 的 accept、发送、短写和关闭处理。Mac 在接受 WSS 和独立 PCM 连接后开启 TCP_NODELAY。按 Axum 的示例在无法配置时保留连接。乐鑫示例用于对照套接字生命周期，本项目仍使用原来的认证、限时写入、队列和硬件回执。没有单独测量 Nagle 延迟，不能把前后差值归因于此选项。
- 慢轮候选应声延迟从提交后 300 ms 降至 120 ms，保留 ASR、唤醒保护、冷却和首 token 限制。缩短候选语，未知、零时长或超过 1600 ms 的缓存不再占用扬声器。复用已有整句道别检查，补充「聊到这儿」「聊到这里」及否定、问句反例。该检查只决定 Luna 对话是否跳过等待语，实际结束仍须设备控制回执。HTTP-only 路径也能认出这两种结束说法。
- [VOI-05](../tests/regression/SCENARIOS.md) 包含回环套接字读写、过长等待语、道别、故事引用等实现检查。ReplyTiming 新增 LongOrSignoff.cfg 复现缺少保护的反例。ConversationClose 的语义分类和状态迁移不变，补充词组走原有 Farewell 类。旧版 300 ms 及允许长句后备的说明仅记录历史实现。

### 复测版本与本机检查

这次只换 Mac App，固件仍为 ac5ca9f9。安装的可执行文件 SHA-256 为 `b5f4d63944c96855800f6447ab8e404765e156250dd981cff455bf707850319f`，codesign 校验通过，未做公证。替换前备份 ~/workspace/temp/esp-bot/installed-backup.t7pBKe3d。替换时设备空闲且没有正在执行、排队或取消中的任务。

- 本机定向 23 项通过。执行 `./tools/check-functional-regression.sh` 通过，报告 ~/workspace/temp/esp-bot/regression/20261212T105347Z-tjuqmu6z/report.md。107 个场景通过，32 个未运行。服务 308、固件 28、core 105、Python 58、控制台 8、套件 23、配置 3、TLA+ 27 个检查通过，控制台和 IDF 构建通过。上轮提醒恢复的偶发失败未复现。没有使用 GitHub CI。
- `./tools/sim-bot intents` 在隔离家庭、模拟设备、真实 Luna 上跑了 50 轮文本对话，耗时约 179 秒。自动检查 50/50 通过。证据位于 ~/workspace/temp/esp-bot/intents/run.dTUj0wTw。5 轮观察到检索，整轮完成时间中位数 9399 ms，其他 45 轮为 2144 ms。官方资料、来源追问和天气均调用了搜索，历史、地理也使用了搜索。两轮冰块浮力解释均直接回答。两个提醒分别添加、澄清、取消，离线设备操作失败后继续答题，故事引用没有触发休眠。
- 语义复核另有问题。english-correct 例句正确，但称把 you 改成 me，与例句矛盾。原句可以改成 “Could I borrow a pencil from you?”，不要机械替换代词。暂未解决。未逐项核实模型引用的气象数据或技术资料。自动通过只对应脚本所检查的条件。

### 复测实板

首次测试 latvoice-5jnp0ty3 时发现 Mac 输出读数已变成 13%。测试音之前已有起音，期间出现新的激活，脚本发了一次 stop，未得到完整可归因结果。随后脚本退出后仍有独立对话活动。没有将这些对话计入结果。改用空闲持续 18 秒以上、再核实串口与收音状态的测试，检测到提前开口就让出，取消脚本的自动 stop。再次测试时 Mac 读数为 44%，小呆仍为 38，未调系统或小呆音量。

latctrl-il9_wu9z 使用 USB 激活、Tingting 190、动态范围压缩与限幅的合成音。比较时须考虑输入处理、激活方式、模型随机性、网络和并行测试负载的不同。各问一次提交，均命中预识别。单位为毫秒，板端首声由同一个设备时钟的 END 到提交差值加提交到短应声求得。

| 输入 | 板端判停到首声 | 板端判停到正文 | 检索 | USB 字幕 |
|---|---:|---:|---|---|
| 为什么冬天能看见呼出的白气 | 802 | 3650 | 无 | 水汽遇冷凝成小水滴 |
| 那夏天为什么看不见呢 | 785 | 4295 | 无 | 夏天的空气通常不够冷 |
| 请上网查一下悉尼歌剧院是哪一年开幕的 | 727 | 11348 | 有 | 1973 年，和[歌剧院官方记录](https://www.sydneyoperahouse.com/sites/default/files/collaborodam_assets/soh-cmp-interactive-1.pdf#page=132)一致 |

检索问的一轮，服务开始到首句 5921 ms，其中搜索事件相隔 3003 ms。首句到 speaking 3184 ms，之后等待设备 ready 又用 1926 ms，再过 127 ms 收到首写回执。用户要求一句话，实际有两段播放。末段结束后进入监听。最后说「今天先聊到这儿，拜拜」，未触发等待语，自动回到 idle。

## 继续实测 · 起音积压和尾帧超时

在同一 Mac 版本及 ac5ca9f9 固件上，去掉合成音的压缩和限幅。latnatural-m08vd5_j 完整词唤醒成功，第一问判停至正文 5795 ms。第二问「那夏天为什么看不见呢」在 35468 ms 开始播放，37155 ms 已回到 idle，37203 ms 关闭采集，38106 ms 才说完。未提交，本地命令计数未见增加。另一次 latdiag-ar5u2k87 用 USB 激活，不开预览，前四问完成，第五轮告别声明了 320 帧，Mac 报 plain_audio_drain_timeout。原始证据无法确定实际缺了几帧，也不能证明这两次异常都由队列积压导致。

### 依据、实现和回归

- 对照本机 IDF 6.1 的 FreeRTOS queue.h 示例、[乐鑫队列文档](https://docs.espressif.com/projects/esp-idf/en/latest/esp32s31/api-reference/system/freertos_idf.html)、[非阻塞套接字示例](https://github.com/espressif/esp-idf/tree/master/examples/protocols/sockets/non_blocking/main)和 lwIP sockets.c、tcp_priv.h。发送队列使用零等待，满时立即失败。对照 [XiaoZhi 的音频队列](https://github.com/78/xiaozhi-esp32/blob/64fce182127080bcb7854c13206dc37a60ccd217/main/audio/audio_service.cc#L493-L503)，避免网络写入阻塞前端。小呆要求整轮完整，不能淘汰旧帧后照常提交。
- S31 每 160 个样本送一块，每块 10 ms。800 ms 授权起音和 1500 ms 单次写阻塞合计最多 230 块。PSRAM 发送队列从 96 块增至 256 块，额外约 105 KiB，未扩大被动监听范围。保留发送超时，连接 PCM 后设置 TCP_NODELAY，设置失败记日志并继续。每轮记录出队时估算的峰值和成功发送单块的最长耗时。提交前再核对队列溢出、回调和采集版本。旧轮溢出不能清除新轮的队列。
- [VOI-01](../tests/regression/SCENARIOS.md) 包含实际 C 判定、[UtteranceCommit](../formal/tla/protocol/UtteranceCommit/UtteranceCommit.tla) 及 ShortQueue.cfg 的旧容量反例。批量模拟起音与单次阻塞，不能代表任意持续断网。[DeferredGateway](../formal/tla/macos/DeferredGateway/DeferredGateway.tla) 已覆盖超时与失效轮次。按 [Tokio 1.54.1 的 write_all 示例和源码](https://github.com/tokio-rs/tokio/blob/tokio-1.54.1/tokio/src/io/util/async_write_ext.rs#L350-L396) 在回环上完整写入带签名的 319 帧，使用真实 WSS 提交 320 帧，保持 TCP 打开。超时无 turn.accepted，原会话新一轮在末帧迟到时等待，补齐后成功接收。此用例人为缺一帧，不涉及实物丢包或真实 ASR。

### 256 帧版本与现场反例

应用镜像 SHA-256 为 `b4df2155d9bd1ddb93d80da3ffd7f2bde47812b189617543980502fd98d26c92`。只写入 S31 应用分区并通过哈希校验。Mac 保持 b5f4d639。完整本机门禁 20261212T111109Z-o_uah2e6 通过，含服务 309 项。以下记录位于 ~/workspace/temp/esp-bot/speech-1212。

- burstcheck-3onsytgg 用同样的四问和道别重测。依次提交 413、304、484、310、362 帧，最后一轮峰值 195 帧，最长一次发送耗时 1300 ms，正常道别，未手动 stop。该峰值超过旧版的 96 帧。四轮正文完整回执，但累计 289 次播放队列取空补零。
- 按 [#43](https://github.com/JasonGuoo/esp-bot/issues/43) 的 [clear-camping-01 和 02](../tests/regression/voice/clear_followup_scenes.json) 使用原语速和接话间隔。burstcamp-yi5bha9i 完整唤醒后长句中断，板端 `sent=0/377 attempts=30 errno=11`，约 1.5 秒触发发送超时，未交给模型，退回空闲。随后对已配对设备发 35 个 ping，平均 11.455 ms、最大 89.757 ms、无丢包，不能排除故障当时的传输停顿。
- burstcampr-q7whaxf9 再次完整词激活，无需重启。分别提交 762、1115 帧，最长写入 18、1245 ms，等待语从提交起 717、844 ms，正文从判停起 7352、3423 ms。USB 字幕 lcd-3、lcd-8 分别回应帐篷点蜡烛和手电筒照被子，未出现旧记录的错题回答。第二问播放结束至设备 END 事件到达约 6568 ms。其间 AFE 仍报告语音，环境里有间歇性声能，无法确认全部来自噪声。没有将此例标为低延迟通过。

## 减少播报断续，给上行重传留出时间

1. 阅读 [Tokio 定时器示例](https://docs.rs/tokio/latest/tokio/time/struct.Interval.html#method.reset_immediately)和本机 1.54.1 interval.rs 的 reset、reset_immediately 与 Delay 实现。参照 [LiveKit AudioSource](https://github.com/livekit/python-sdks/blob/main/livekit-rtc/livekit/rtc/audio_source.py) 的有限音频队列、按帧估算待播时长和中断清理。本项目仍由板端硬件回执确认消费。收到匹配的 ready 后，独立 TCP 先发最多 12 个 20 ms 包，对应板端一个播放队列。每帧都回到 select，发送队列满就等正常的下一次 tick，保留最终帧和结束标记的原子预留。纯 WSS 和无硬件回执路径不变。[NET-02](../tests/regression/SCENARIOS.md) 和 [PlaybackDisconnect](../formal/tla/protocol/PlaybackDisconnect/PlaybackDisconnect.tla) 检查预送上限、停止、断线与满队列。
2. Mac 签名校验通过，正式版本 `20d387ecb39edbb220a3971f467cd3ca1455be11a5da27b28796d6a33259e84b`，备份 ~/workspace/temp/esp-bot/installed-backup.bjmWQai8。仍配 b4df2155，leadcheck-0yvlwwrk 再跑同样五轮。共 12 段播完，按回报的 PCM 字节数折算 44.552 秒，补零 62 次。上版 11 段、45.506 秒、补零 289 次。网络状态和模型措辞有变化，不能由此推断长期改善比例。正文从判停起依次 8474、3675、4119、2871 ms，第一问又触发检索。第一、二、四问判停到短应声 795、665、751 ms，第三问直接播正文。最后道别自动退出。第四问从播放器退出到收到 END 约 3986 ms，仍偏慢。
3. 对照 [ESP-IDF S31 lwIP 文档](https://docs.espressif.com/projects/esp-idf/en/latest/esp32s31/api-guides/lwip.html)、[乐鑫非阻塞发送循环](https://github.com/espressif/esp-idf/blob/master/examples/protocols/sockets/non_blocking/main/non_blocking_socket_example.c)、本机 6.1 的 lwip/Kconfig、lwipopts.h、tcp.c 和 [S31 iperf 配置](https://github.com/espressif/esp-idf/blob/master/examples/wifi/iperf/sdkconfig.defaults.esp32s31)。实装 TCP 初始重传时间为 1500 ms，慢定时器 500 ms，实际重传时间还会随链路变化。应用原截止时间同为 1500 ms，有可能在重传生效前放弃。保持非阻塞发送，单包最多 2200 ms，每次等待不超过 50 ms 或剩余时长，期间复核会话与停止。未套用吞吐测试的全局大窗口。发送队列最终为 320 块，容纳 80 块起音、220 块采集和 20 块余量。相对 256 块版本再多约 42 KiB PSRAM。极端情况下失败可能晚报 700 ms，持续断网仍会失败，不重放残句。

## 播放中断与判停时间复核

应用 acb7a654 已刷入并通过哈希校验。本机门禁 20261212T112005Z-vv1u9tho 通过。以下为珀斯时间，Mac 20d387ec，设备半双工。

- rtocamp-stbc1jhx 再跑 #43 前两问，唤醒分数 0.990，提交 762、1276 帧，队列峰值 131、126，最长单写 1291、1404 ms。判停至短应声 711、1157 ms，至正文 6974、8518 ms。USB 字幕 lcd-7、lcd-9 回应了相应问题。第二问本机播放输入结束于测试计时 36573 ms。板端先在 36471 ms 报 END，306 ms 后再报 START，直到 44721 ms 才再次报 END。未保存现场录音，无法归因于键盘。
- rtostop-tnwucp87 第一句中间停顿 550 ms，作为一问提交 425 帧，字幕出现叶绿素。最长单写 1455 ms，正文 10051 ms，多出 110 次播放取空。第二问企鹅故事在计时 40432 ms 开播。测试脚本于 40899 ms 通过 USB 主动停止，41075 ms 出现 plain_audio_disconnected，41080 ms 收到取消，41095 ms 回到空闲。再次激活后 162 ms 收音就绪，再次停止正常。19:00 至 19:30 日志唯一的取消记录是 19:25:18.058 的 device_stop，和这个测试对得上。用户听到的内容不确定，不能据此判定为同一次。硬件完成回执本身也排除不了中途补零或模型提前结束。
- rtocontrol-zd64qenl 关闭预览，停顿问题、一加一和告别全部完成，正文 3123、3289 ms，未见新增取空。一次 END 到关闭相隔 648 ms，但首写报告的判停与提交之差仅 205 ms。发送线程的阻塞时间会漏计并导致重复等候。

对照乐鑫 [ESP Timer 文档](https://docs.espressif.com/projects/esp-idf/en/latest/esp32s31/api-reference/system/esp_timer.html)、[官方示例](https://github.com/espressif/esp-idf/blob/master/examples/system/esp_timer/main/esp_timer_example_main.c)、本机 IDF 6.1 的 esp_timer_impl_systimer.c 及 [LiveKit 的 last_speaking_time](https://github.com/livekit/agents/blob/main/livekit-agents/livekit/agents/voice/audio_recognition.py#L109-L140)。应用 24867fb5 使用同一设备单调时钟的实际 END，拒绝旧值和未来值，缺失时回退当前时刻。保留短暂停顿时的续说保护，发送恢复后不再重复等 200 ms。[UtteranceCommit](../formal/tla/protocol/UtteranceCommit/UtteranceCommit.tla) 检查 NoEarlySeal 和 NoSecondWait，实际 C 用例覆盖晚 430 ms 和重新起音。仅刷应用，校验通过。本机门禁 20261212T112904Z-rzdr_f33 通过。

## 敲键盘时保持播报

- 12 月 12 日对照 LiveKit 的[语音示例](https://github.com/livekit/agents/blob/main/examples/voice_agents/basic_agent.py#L89-L94)、[轮次文档](https://docs.livekit.io/agents/logic/turns/)和[打断源码](https://github.com/livekit/agents/blob/main/livekit-agents/livekit/agents/voice/agent_activity.py#L2650-L2656)。采用持续语音加转写内容的组合条件。中文不能直接用空格分词计数，现有 RMA 也只返回整段结果。本项目在确认之前保持原音量和进度，不做试探性静音。
- 复用 [Earshot 1.2.2](https://docs.rs/earshot/1.2.2/src/earshot/lib.rs.html) 的 16 kHz 检测接口，按 256 样本分帧。连续 15 帧分数高于 0.65 才尝试本机空闲 ASR。允许「等一下」等简短明确指令，普通话语至少四个有效字符并有结束线索。过滤空白、重复音、明显残句及与当前朗读重合的文本。无法证明声源是真人，也无法保证语义完整。电视对白、错听的回声可能误报，长句或过轻的短句可能漏报。每段只试一次，首个候选被拒绝后同段后续插话可能错过。
- 阅读乐鑫 [WebSocket 示例](https://github.com/espressif/esp-protocols/blob/master/components/esp_websocket_client/examples/target/main/websocket_example.c)和实装 1.8.0 的发送锁、分片和失败路径。短包用已认证 WSS 和独立发送任务，播放和本地触摸停止都不等确认。[协议字段与过期处理](../firmware/components/bot_audio/INTEGRATION.md)和 [InterruptCapture](../formal/tla/protocol/InterruptCapture/README.md)记录两端约束。普通 VAD 即使标记 echo_safe 也不能打断。LocalOnly.cfg 保留旧行为反例。默认关闭声学插话，继续支持触摸停止和补一句。
- [BOT-113](../tests/regression/SCENARIOS.md) 覆盖模拟按键脉冲、静音、残句、回声、旧确认和真实加密连接。四种配置的 WSS 回环使用真实 VAD、注入转写，收到确认后原播放仍可完成并接下一问。另跑 installed_chinese_interruption，本地 Tingting 合成「等一下」经热 RMA 识别，检测和转写两次约 223、126 ms。同一句在被朗读文本中则拒绝。此处不含采集、传输及扬声器回声。
- 已签名 Mac 可执行文件 `1a1487101a9aacc7f03a95377cf1f0188e5a433528666bfa6a2f32f01badc8fd`，备份 ~/workspace/temp/esp-bot/installed-backup.jeNcQ2MD。启动后 S31 自动重连。

### 实验固件与反例

在 S31 上临时同时开启 BOT_AUDIO_HARDWARE_REFERENCE_AEC 与 BOT_AUDIO_AEC_BARGE_IN。保留 NVS、模型区和音量。以下由 USB 指令激活、Mac 内置扬声器合成中文，未主动按停。没有用真人录音或真实键盘声。

| 应用与现场记录 | 播报中加入的声音 | 结果 |
| --- | --- | --- |
| d095cb4d，gatecase-grk3n37f，第一问 | 故事第一句中播放 9 次模拟敲键，间隔 96 ms，每次 6 ms | 该段结束时记录 lost=1，未送检，原回答四段均有完成回执 |
| 同次第二问 | 首段开播后约 644 ms 调用播放器说「等一下」 | 末段采样时 ring=28、allowed=1，随后原句结束，没有确认，漏检。两次故事合计 10 段含短应声，32.06 秒，取空计数增加 2。告别回空闲 |
| d095cb4d，gatelonger-lnzrzapa | 5.93 秒长段中说「先停一下」 | 参考一度无效、lost=1，后续不能拿残句发起打断。未送检，漏检。原答案两段完成，告别回空闲 |

第一版同时要求起音经过 900 ms、末帧仍有持续残余能量。28 帧仅 896 ms，不能凭日志确定是哪一个条件阻止这次发包。复核 [S31 AFE 示例与起音缓存](https://docs.espressif.com/projects/esp-sr/en/latest/esp32s31/audio_front_end/README.html)和 [LiveKit 结束事件的处理](https://github.com/livekit/agents/blob/main/livekit-agents/livekit/agents/voice/audio_recognition.py#L1470-L1487)，按同一次原生 VAD 的实际缓存样本计数。达到 14336 样本可交 Mac 检查，较短的 8000 样本以上还要求此前有持续残余能量且已收尾。离散按键不能跨起音累加。丢起音、缓存溢出、参考失效仍不允许打断。加入 BOT-113，InterruptCapture 检查 60 个不同状态，保留四个预期反例。

本机 20261212T114436Z-rjivd5ay 未通过。新增的真实 RMA 用例被识别为未登记跳过，另有上文的提醒恢复用例再次偶发失败。已登记需模型的可选用例并单独运行，另加必跑 WSS 回环用例，保留提醒断言并打印失败结果。20261212T114745Z-cuj242fn 完整重跑通过，107 个场景通过、32 个不在自动验收范围。

### 复测与发送资源

- 实验应用 0bf0ea5a 校验通过。gatecheck-dm0g9i7n 的模拟敲键在企鹅第一段播放期间实际发出。两问的 6 段共 28.116 秒，全部完成，新增取空 0 次。海豚那轮 USB 的 ready 比 Mac 日志的 ready 早 24 ms，脚本误判为已结束，没有送出预定短句。修正临时脚本后另测。gateword-htud76b_ 在 8.806 秒的袋鼠回答中确实播放了「等一下」，起音丢失，没有打断。两段都正常播完，未见新增取空。
- 两轮中都各有一次未播放插话时形成 14336 样本候选，strong=0。无发包结果、无服务端决策，不能把保持播放归功于 Mac 判定。板端此前按需申请内部栈，没有输出任务创建失败原因。追加状态日志，不保存波形或转写。20261212T115630Z-512w3hp3 本机通过。提醒组测试 18 项重复 50 轮通过，暂未定位早先的偶发失败。
- 对照 [S31 外部内存约束](https://docs.espressif.com/projects/esp-idf/en/latest/esp32s31/api-guides/external-ram.html)、IDF 6.1 本机 [带内存能力的任务示例](https://github.com/espressif/esp-idf/blob/master/components/freertos/test_apps/freertos/misc/test_idf_additions.c) 和 [删除实现](https://github.com/espressif/esp-idf/blob/master/components/freertos/esp_additions/idf_additions.c)。该配置允许显式外部栈，自删需要额外清理任务。沿用 secure_media 的 PSRAM 栈及长驻方式，仅实验版增加 8192 字节栈和一个指针槽。任务只处理 WSS 发送，不执行擦写和深睡眠。每次发送前复核租约、连接与 150 ms 时限。无法创建就不送检。更新 InterruptCapture 为 72 个不同状态，四个反例符合预期。

### 真实配对连接的结果

- 23b95c79 已在 S31 应用分区通过写入校验。gatesend-c88bc7u0 首问为猫咪打呼噜，第二问为彩虹。板端第一段播报期间发出按键模拟音。两问均自然播完，含短应声共 6 段、34.436 秒，新增取空 0。Mac 对 4 份真实候选都返回 declined，未发生打断。模拟音结束后才形成第一份候选，不能将某份候选直接归因到敲键。判停至应声 2150、911 ms，至正文 5318、5982 ms。第一段短应声从 USB 就绪日志到本机收到 ready 又过了约 1.3 秒，不能只依据合成速度解释慢首音。
- 第二问播放期间，测试计时 44692–46329 ms 播放「等一下」，该段开始就记录 lost=1。下一份候选在 50898 ms 才生成，不能当作这次短句的 ASR 结果。gatemid-n3otgsfg 调整到月亮回答中段再说，仍然丢起音。前一段播放快结束时已有候选因 DRAINING 被正确丢弃。本次新增 7 次取空，测试告别没被及时检测，约 6 秒后才有另一次起音，110 帧上送后 Mac 判 no_speech 回到空闲。未将这些漏检归因到实际说话人的音量或设备模型。
- 完整本机回归 20261212T120711Z-q3s1ee2f 通过。含 314 项服务端、28 项固件主机、27 个孪生及关联用例、控制台和 IDF 构建。107 个自动场景通过，32 个未在该门禁执行。实板未证明说话人身份、真人键盘误报率、完整插话或整晚稳定性。未触发 GitHub CI。
- 核对仍开放的 [#43](https://github.com/JasonGuoo/esp-bot/issues/43) 和 [#27](https://github.com/JasonGuoo/esp-bot/issues/27)。旧记录里待实现的保留起音和确认隔离已有代码，双讲仍不可靠。下一步在同一采样序号下区分授权前已有语音、VAD 缓存早于授权、参考丢失或削波、缓存溢出。逐项计数，避免记录原始室内声音。没有降低有效参考要求。另行保留 [#33](https://github.com/JasonGuoo/esp-bot/issues/33) 的完整验收和 [#34](https://github.com/JasonGuoo/esp-bot/issues/34) 的睡眠唤醒验收。

## 最终安装与默认配置复测

Mac 保持 1a148710，本机 codesign --verify --deep --strict 通过。S31 实际安装 `4c394e0d5e4f7bdd94d4ccfcca6a092e0a213f500755d408eb63034ab93a3dff`。恢复时默认构建目录的增量基线与实验镜像不同，第一次快速校验未通过。esptool 5.6.0 自动用应用基址 0x10000 重新写满 8372640 字节并校验成功。已重新连接，音量 38、阈值 80，保留触摸停止、补一句和半双工。生产配置播报时不发起声学送检。

均由 USB 激活。以下首声是从板端最终 VAD END 到首次成功写入硬件的估算，依据正文报告的 END 至首写减去提交至首写，再加上短应声的提交至首写。没有测量说话人实际停嘴至耳朵听见的时长。

| 记录 | 输入 | 判停至应声 | 判停至正文 | 观察 |
| --- | --- | ---: | ---: | --- |
| gatefinal-anfj006_ | 「请告诉我」停 550 ms 后问树叶 | 805 ms | 5524 ms | 一次提交 266 帧，屏幕 lcd-3 回应叶绿素。3 段共 11.688 秒，新增取空 0。起音记录偏晚，不能断言前四字都识别到 |
| 同次追问 | 一加一等于几 | 无 | 无 | 监听已就绪但未见 START。未提交，脚本未继续发告别。监听从 1797078328101 至 1797078388117，约 60 秒后自然回到 idle |
| gateclear-0gt5px7h | 企鹅为什么不怕冷 | 577 ms | 5287 ms | 测试播放器增益从 1 调为 1.55，系统音量不变。提交 452 帧，最长单写 1850 ms、峰值 217 帧，lcd-10 回应羽毛和脂肪 |
| 同次追问 | 一加一等于几 | 890 ms | 3186 ms | 提交 222 帧，lcd-17 显示一加一等于二。两问 5 段共 14.75 秒全部完成，新增 3 次取空 |
| 同次告别 | 今天先聊到这儿，拜拜 | — | — | 332 帧，完成后自动回到空闲。未手动停止或重启 |

复测结束时单台设备连接，串口释放，无排队、运行中或待取消的任务。音量较低的短追问仍有漏收。两次输入的首问、语速间隔和现场声音存在差异，不能从单次对照断定增益就是唯一原因。
