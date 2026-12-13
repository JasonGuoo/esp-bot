# 从收音到首段播放的修改与复核

## 起点与计划

基线 78f8651。四次 S31 诊断录音对应的正文首写为 4279、6795、4570、7112 ms。问题句的源文件 4368 ms，启动播放器后 3037 ms 即提交，末尾的“拿手菜”缺失。源 WAV 直送 ASR 能辨认。未保存房间录音，不能推断当时 AFE 的逐帧状态。首轮和末轮的起音日志晚于播放器结束。当时的测试器只看轮次完成，可能把误听和应声当成成功。

1. 先在生产判定函数复现正常声、低能量停顿、轻声续说，保留点击和持续噪声对照。对齐采集就绪与输入，区分候选停顿和不可撤回提交。
2. 在 Mac 对比相同模型、音色、语速、文本的整句和连续变声。冻结文本后允许合成与播放重叠，尾帧等待完整校验。
3. 在真实发送路径检查取消、序号、显示依赖、旧设备降级。以同一轮首写与真实播放完成回执验收。预识别失效、停止、后台阻塞和旧回执沿用原有门禁。
4. 运行完整本机门禁，另做真实模型和设备验收。任何自动通过均不代表真人听感、远场漏字或免手打断通过。

## 参考与边界

- [ESP-SR AFE 官方示例](https://docs.espressif.com/projects/esp-sr/en/latest/esp32s3/audio_front_end/README.html) 结合本机 ESP-SR 2.6.1 的 esp32s31 头文件。沿用单一采集者、feed/fetch、重置与错误处理。官方示例中的 vad_cache 可能早于授权，继续使用本轮起音缓存。沿用项目已核对的 [S31 AFE 与硬件参考记录](review-responsive-voice-2026-12-12.md)。
- [LiveKit Agents 的音频识别状态](https://github.com/livekit/agents/blob/main/livekit-agents/livekit/agents/voice/audio_recognition.py) 将语音活动、候选结束与最终提交区分。这里采用固件内受限尾段和已有 Mac 预识别撤销，无需引入另一套媒体会话。
- [Qwen3-TTS CustomVoice 示例](https://github.com/QwenLM/Qwen3-TTS/blob/main/examples/test_model_12hz_custom_voice.py) 与已安装 mlx-audio 0.6.8 的 streaming_step。上游示例交付整句；本机 MLX 已有增量输出。参考 [FFmpeg pipe](https://ffmpeg.org/ffmpeg-protocols.html#pipe) 和 [rubberband](https://ffmpeg.org/ffmpeg-filters.html#rubberband)，在受现有进程组监管的同一个滤镜图保持重采样、音调与回声状态。使用原始 PCM 避免流式 WAV 长度回写。需要支持 librubberband 的 FFmpeg。
- [Rust 测试运行器](https://doc.rust-lang.org/book/ch11-02-running-tests.html) 及 [libtest 源码](https://github.com/rust-lang/rust/blob/master/library/test/src/lib.rs) 与 [nextest 资源组](https://nexte.st/docs/configuration/test-groups/)。本机 Rust 1.90。首次完整运行的服务组通过，但 TLA 关联测试中的提醒对账收到 assistant_busy。不同夹具共享进程级四槽信号量。统一 libtest 线程数为 4，保留单个测试内部的并发和原断言，未改生产限制、未重试掩盖失败。上游 main/master 仅供源码对照。

- [Earshot 1.2.2 Detector](https://docs.rs/earshot/1.2.2/earshot/struct.Detector.html) 与本机对应版本源码，以及 [LiveKit Silero 的状态转换](https://github.com/livekit/agents/blob/main/livekit-plugins/livekit-plugins-silero/livekit/plugins/silero/vad.py)。每路独立累积起音与连续安静的样本。带噪回放反例中，4 倍增益时最长连续安静只有 22 帧，直接用原音是 244 帧，故把识别增益与端点检测分开。
- [RealtimeTTS 的 first fragment](https://github.com/KoljaB/RealtimeTTS/blob/master/RealtimeTTS/text_to_stream.py) 和 [LiveKit 的流式适配器](https://github.com/livekit/agents/blob/main/livekit-agents/livekit/agents/tts/stream_adapter.py)，参考首段最小长度和有序送播。保留现有 Rust 分句、表情与设备回执，未引入 Python 播放器或额外重试。

- [Tokio 的延时行为](https://docs.rs/tokio/latest/tokio/time/enum.MissedTickBehavior.html)、[Interval 实现](https://github.com/tokio-rs/tokio/blob/master/tokio/src/time/interval.rs) 与 [LiveKit 的播放进度控制](https://github.com/livekit/agents/blob/main/livekit-agents/livekit/agents/tts/stream_pacer.py)。仓库锁定 Tokio 1.54.1。Delay 会累积调度漂移。仅在有设备硬件回执的 TCP 路径、初始预送后且成功入队时按原计划时刻恢复，最多补到一队列。每次 select 只送一帧，满队列、等待合成沿用普通轮询，Stop 保留竞争机会。无法追回期间已经发生的欠载。

## 协议与约束

- 当前板仅在采集和链路同时就绪后发 audio.capture_ready，Mac 核验 runtime 和 stream_id。旧设备仍能对话，缺少就绪证据的硬件测试不得通过。保留播放后的回声保护，未上传未授权音频。
- 在原始强起音路径外，连续 120 ms 的软信号与 AFE 人声共同允许起音。普通结束先保留约 320 ms 的本轮采集，有持续能量可延至 520 ms，随后仍由既有交接逻辑排空。设备停止和权限撤销优先。弱输入的原始质量先独立记录，Qwen ASR 单独做有上限的增益，声纹无此增益。对低活跃度的有声设备回合，入语义日志前复用 Earshot 做二次筛查。此检测无法证明讲话者身份或意图。
- 遇到持续噪声令设备迟迟不关麦的情况，协商 endpoint_v1 后 Mac 逐个 16 ms 窗口判断。至少连续 192 ms 高人声概率后，须连续 1120 ms 低概率才提示结束。设备复核同一轮、流、序号差不超过 4 帧、到达未满 80 ms、无在途回调、队列排空、采集版本未变后才能提交。提示只参与已授权收音，不触发唤醒或打断。旧板继续自主判停。
- session.open 输出协商 pcm_stream=1。同一输出租约内，自足纯语音的所有合格段都支持增量，受现有规划上限和最后一个保留槽位限制。实时语音主路径允许在首个至少 9 个汉字、引号和括号外的中文逗号或分号处分段。其余段沿用原分句规则。两路合成可重叠，第二段即使先就绪也等待首段完成合成，设备仍逐段核对回执。worker 的 JSONL 中间消息含请求标识、字节偏移和 PCM。Rust 在 7680 字节时通知，每段缓冲不超过 120 秒。最终 WAV 与累计字节完全匹配才放行最后一帧。无协商和未达到预缓冲时保留整句路径。中途取消销毁生产者，拒绝在已播前缀后拼另一音色的降级结果。
- 音频描述符的 pcm_stream=1 表示 bytes 是上限。原有 TCP 认证帧序号与结束标记决定实际帧数，短帧后不得追加，设备反馈的字节、帧和样本数仍由 Mac 核对。parallel_caption 只给没有视觉依赖的语音，文字展示可以并行，片段完成仍需显示与声音的终态回执。模型首文本之前另记 turn/start RPC 和本地工具耗时，无法从这个 RPC 推断服务商内部排队时间。
- [场景与实板入口](../tests/regression/voice/SCENARIOS.md) 和 [TLA+ 孪生](../formal/tla/protocol/VoicePipeline/VoicePipeline.tla)。旧行为反例单列 EarlyCommit.cfg。模型假设输出步骤能获得调度。网络卡顿、时钟、有限队列和真实声音须另测。

## 本机证据

在已安装的 Qwen3 1.7B 8bit、Vivian、语速 180 上热身一次、每句三次，时间单位 ms。预缓冲完成表示已有 240 ms 变声 PCM，尚未包括网络和设备。

|含标点字数|旧整句中位|新首块中位|新预缓冲中位|新整句中位|
|---|---:|---:|---:|---:|
|8|809|160|267|644|
|20|2083|154|260|1543|
|37|3827|165|272|3496|

真实 worker 的整句与增量两次合成均通过，增量块与本轮最终 WAV 逐字节相同。独立安装版中文插话测试中，热 ASR 和 VAD 确认约 104 ms，也拒绝回声。生产仍采用半双工，保留触控停止。没有声称声学插话已经可用。

## S31 分版实测

板端音量维持 38。使用 Mac 合成声经空气到 S31，在真实会话中使用家庭库和 Luna。只刷应用分区并校验，固件从 678e8923 更新到 f66fd926。每次 Mac 安装前检查空闲，备份、签名校验并检查重连。下列目录均相对于本机私有的 ~/workspace/temp/esp-bot。未把家庭库或现场音频加入仓库。

|版本与运行目录|启动|设备判停至正文首写 ms|观察|
|---|---|---|---|
|620ec5ce / trial-c3xtb7gu|USB|2053|转写与问题不符，按失败处理|
|620ec5ce / trail2-z_r887b8|USB|1811、2828、2674|蜗牛改当厨师和追问名字都承接了，第二问输入仅 4368 ms，额外等待 17484 ms。补了迟交检查与辅助判停。首轮两段间约 2900 ms|
|ff0f60c0 / finalvoice-hlrltc0d|USB|2390、2999、2043|小熊改当园丁，记得星星熊船长。四次提交相对输入结束约 1695、1902、1367、1364 ms，均本地判停。第二轮未过首写预算|
|2499dfa2 / breadvoice-qui2k9mi|完整关键词 0.971|2172、2482、5462|面包店命名、配方、追问、道别全部完成。第一轮提交迟 2248 ms，第三轮没有提前交付前缀，首句形成至首写回报约 3348 ms，含模型工作进程耗时 1644 ms。板端累计补零数由 0 增至 70。不能将差值都算在合成上|
|2ba9eada / moonvoice-0898qsk5|USB|2168|这轮设备实际第一段超出标称时长 545 ms，硬件段间隔 1416 ms，Mac 收报仅间隔 84 ms。测试因超时失败，播完后停止追问。随后测得 Mac 一分钟负载约 113，12 核、交换空间已用约 10.8 GB。负载和故障同时出现不能证明唯一原因。以后用设备单调时钟检查段间停顿|

表中时间是设备判停至正文第一次硬件写入，未计人说完到判停的等待，也不等于空气里听到第一字。turn/start 的 RPC 耗时由首文本事件附带报告，其日志到达时间不表示请求发起时间。测试分别记声源结束至首写回报、RPC 自报耗时、正文和应声。不以应声、纯文本或播完回执单独判成功。

## 高负载下的采集反例和修正

2ba9eada 配 f66fd926，rainvoice-3j260jyj，12 核 Mac 一分钟负载 121.29。水坑第一问实板打印 reason=mac，575 帧，第一次确认 Mac 辅助判停走通。声源标称结束至提交 1814 ms，板端判停到正文首写 3606 ms。Mac 收到提交到理解 450 ms，再到首字 2054 ms，首分句再 229 ms，变声预缓冲再 808 ms，设备首写回报再 75 ms。这条首声用例仍失败。第二问在串口计时 35273 ms 发生 TCP 部分写入超时，sent=105/377，43 次尝试，errno=11。35307 ms 停止收音，35786 ms 测试噪声才开始，未产生转写。测试器正确判为 no_understanding。

对照本机 ESP-IDF 6.1 的 lwIP tcp.c 初始 RTO 与 tcp_backoff、[乐鑫非阻塞发送示例](https://github.com/espressif/esp-idf/blob/master/examples/protocols/sockets/non_blocking/main/non_blocking_socket_example.c) 和 [S31 套接字文档](https://docs.espressif.com/projects/esp-idf/en/latest/esp32s31/api-guides/lwip.html)。沿用此前 [XiaoZhi 音频队列对照](review-responsive-voice-2026-12-12.md)。当前实现保留非阻塞发送和双端连续帧校验，不允许淘汰音频前缀。零进展仍为 2200 ms，部分进展按一次额外名义退避增加 3000 ms，整包从第一次发送开始计时，不随进展展期。只续发剩余字节，绝不向新连接补发旧音频。实际 TCP 重传时间随链路变化，不能保证任意阻塞可恢复。等待每次最多 50 ms，重新核对停止和会话。PSRAM 由 320 增至 620 块，额外约 195 KiB，覆盖 800 ms 授权起音、5200 ms 单次阻塞和 200 ms 余量。旧容量反例在 UtteranceCommit/PartialWrite.cfg。代价是部分包的持续断网最长可能多等 3 秒才报错。

## 传输修正与独立验收

S31 应用 dc86b6235b5c0876d009beaa908cf2e8a9b60e2430c5ab1826ee41c746074c03，Mac 可执行文件 2ba9eada2c4b7ee9ae4b5867ecfea55cbb8332ca9b046dd34ba61e23d84074f0。实板写入校验和运行完整门禁后本地固件哈希一致。完整运行 ~/workspace/temp/esp-bot/regression/20261213T070753Z-lrl246q_/report.md 通过 111 个场景，33 个独立验收或暂缓未运行。含服务 328、核心 108、Python 64、主机固件 28、TLC 29 项及前端和固件构建。VoicePipeline 探索 738 个不同状态并复现旧版过早封口反例，UtteranceCommit 复现两种旧队列反例。使用本机检查，无 GitHub CI。

### 阳台追问与模拟敲击

herbvoice-hjlovokr 使用 USB 启动，三问都回答罗勒，之后告别退出。音量 38。第二问的声源按标称时长结束时，外部脚本启动 2.7 秒合成短促脉冲，串口采集在播放期间结束并提交。脉冲源为 16 kHz 单声道，随机种子 1989，每 90 ms 前 20 ms 为正弦平方窗乘均匀噪声，峰值上限 4400。未测真实键盘或免手打断。四轮最长单写为 5、5、5、21 ms，未再次遇到长 TCP 部分写阻塞，无法从这次上板判断额外续写是否足够。

|轮次|一分钟负载|声源结束至提交 ms|判停至正文首写 ms|声源结束至正文首写回报 ms|正文最长段间隔 ms|
|---|---:|---:|---:|---:|---:|
|推荐香草|74.52|1084|4137|5018|74|
|追问日照|64.65|1397|4653|5854|67|
|追问泡茶|53.52|1393|2177|3376|113|
|告别|48.10|1320|无声关闭|无|无|

本轮串口未见补零。前两轮因首声失败，保留失败并用 --continue-on-latency 继续。第二轮提交至理解 152 ms、理解至模型首字 2411 ms、首字至首分句 1240 ms、首分句至预缓冲 563 ms。仅本地 turn/start RPC 为 2 ms，不能据此推断远端模型的内部排队、生成或网络耗时。上述各阶段来自 Mac 日志，另有设备判停至提交与网络回执时间。

### 误关会话与复测

planevoice-xeur5kfn 的完整词得分 0.989，语音转写正确，Luna 随后调用 device.end_conversation。板上只有短应声，未收到正文，设备退回空闲。该轮应声在板端还超出标称时长 982 ms。对照本机 Codex 0.170.0 的 [动态工具记录](review-luna-tools-2026-12-05.md)、[官方 app-server 协议](https://developers.openai.com/codex/app-server/)、[Codex 的结果处理](https://github.com/openai/codex/blob/main/codex-rs/core/src/tools/handlers/dynamic.rs) 和 [Agents SDK 的工具输入防护](https://github.com/openai/openai-agents-python/blob/main/src/agents/tool_guardrails.py)。复用当前回合的 flow::closing 检查纯道别，未确认就返回拒绝回执，原模型仍可回答。保留现有端内停止、休眠和工具权限控制。这项取舍会拒绝含糊转述和部分复杂道别，避免用过去的道别直接关闭当前问题。VOI-11 覆盖原话、有无问号、否定、含糊承接和明确告别。ConversationClose/UncheckedProposal.cfg 记录旧路径反例。

Mac 更新至 6034698067b78d2e5bda6623638d4f9942cbf97a724e2b13c73465955f518a2b，前一版备份 installed-backup.RCIYrjS7。S31 仍为 dc86b623。

flightvoice-s27h3doe 复测同一道纸飞机问题。完整唤醒词得分 0.971。三轮内容均回答，第三轮准确提到总是往左转、刚飞出去就往下掉，第四轮才明确告别。负载 1.94～2.42。四轮提交相对标称输入末尾为 1133、1072、1362、1378 ms。正文首写 4546、2412、3321 ms，源结束到回报 5501、3293、4491 ms。第 1、3 轮理解完成至模型首字 3612、2497 ms；首字至首分句 351、251 ms；合成至预缓冲 286、300 ms。首次回答第二段到第三段间隔 3156 ms，第三段 407232 字节，仍走了整段合成。本次实板没有新补零，低机器负载也可能遇到模型延迟。保留首声和段间停顿两项失败。

### 后续各段增量播放

沿用原来两个 TTS 工作进程、原有 FIFO 和同一硬件回执门禁，移除按前两段数量限定，所有符合条件的语音段均可开流。没有增加 TTS 并发数。默认最多 16 段，最后一个槽位仍为部分结果保留。图像依赖、旧设备、不可冻结内容仍由整段路径处理。复用前述 LiveKit 顺序控制和 FFmpeg 单滤镜图，VoicePipeline 增加后续段，检查 770 个不同状态。第三段在 EOF 前可读，已加入 VOICE-02。

Mac 签名程序 cde2b8290a7073ee3f45d1fb8793da8378f83581749abe17031e984e1171b212，前一版备份 installed-backup.UvqsXAHe。S31 固件为 dc86b623。

## 最终验收结果

完整本机报告 ~/workspace/temp/esp-bot/regression/20261213T072712Z-nyeiso72/report.md。111 项自动场景通过，33 项未运行（独立验收 31，暂缓 2），包括 29 个 TLC 检查及关联回归。服务端 330 项通过、20 项忽略，核心 108 项通过、1 项忽略。控制台与 IDF 构建通过。未运行 CI。

最终实板 lettervoice-fhdbruhm 由 USB 主动激活，使用 Mac 合成语音。首次讲三句小刺猬送信的故事，追问打湿了怎么办时接上故事里的叶子伞，下一问回答送信者是小刺猬。最后明确告别，设备回到 idle。四轮转写全部符合判据。正文分 4、3、1 段，段间最长 67、62、0 ms，串口补零计数 42 → 42。第一段到第三段均有增量输出记录。音量保持 38，测试结束后串口释放，服务已连接。

|轮次|标称输入结束至提交 ms|判停至正文首写 ms|声源结束至首写回报 ms|理解至首字 ms|首字至分句 ms|分句至预缓冲 ms|
|---|---:|---:|---:|---:|---:|---:|
|讲故事|1314|2235|3354|1366|320|280|
|追问信被雨打湿|1392|3664|4869|2702|378|302|
|回忆送信者|1200|2111|3117|1204|359|281|
|明确道别|1354|无声关闭|无|无|无|无|

**实板整组失败**。第二轮首写仍超出 2500 ms，未调整阈值。等待首字本身已超过这个预算，含宿主准备、网络及上游等待，不能由本机日志再细分服务商内部耗时。本次未更换主模型或将家庭对话额外发送给其他服务。不同文本、工作负载和链路的少量实测不能当作受控对照或长期分位数。未验证真人远场、长时间并发压测、真实键盘、可靠免手打断及异常网络下的最终续写上界。
