# 小呆收音、停顿和首声复测（2026-12-12）

## 复现和修改

- 空闲 S31 通过 USB 的 wake 命令走触摸激活路径。旧版进入 listening 后 2.70 秒就提交了 240 帧，此时计划的四秒安静期尚未结束，Mac 返回 audio_too_quiet。不能据此认定 ASR 把整句话听错了。
- 触摸、完整唤醒和追问的首次起音均要求授权后原始能量和 AFE VAD 同时符合条件。板上 16 kHz 输入每块 10 ms，扣除直流，160 ms 内至少四块达到 −42 dBFS。有效证据保留 320 ms 对齐 AFE。明确补充沿用原策略。已起音后优先采用 VAD 结束事件，轻声尾音无需逐帧通过起音门槛。文末记录了第二轮增加的持续静音结束条件。Mac 仍独立检验整段质量，统计窗口、直流处理和活跃比例与板端不同。
- 说到一半又继续时，VAD END 后 200 ms 内同一轮的新能量可以延迟提交，最多等到 END 后 520 ms。只延迟封口，不授予录音权限。真正 START 取消上次 END。保留原有 PCM 入队、回调、版本号、令牌和截止条件。不拼接激活前的缓存。
- Mac 启动空闲时尝试预载 RMA Qwen ASR，五秒上限，前台激活可取消，不传音频。首句可接管空闲且存活的相同 TTS 工作进程，忙时直接用独立首句通道。短应声按提交后 550 ms 与打开会话后两秒中较晚者计算，ASR 成功后才可能发出，首个模型 token 取消应声，保留 20 秒冷却。此计时不包含设备传输、排队与硬件写入耗时，不能视为首声保证。
- 保留半双工、完整唤醒词、单次静默重试、用户音量与配网。USB stop 检查本地中止和恢复，不能用于判定声学打断。

## 依据和边界

先核对 [ESP-SR AFE 文档与例程](https://docs.espressif.com/projects/esp-sr/en/latest/esp32s3/audio_front_end/README.html)、[VAD 缓存说明](https://docs.espressif.com/projects/esp-sr/en/latest/esp32s3/vadnet/README.html) 与[已固定版本的官方示例和 XiaoZhi 源码记录](review-silent-input-2026-12-05.md)。在线文档是 S3 通用接口参考，本板使用 S31、IDF 6.1、esp-sr 2.6.1、WebRTC VAD，起音和延迟各 128 ms，静音 600 ms。沿用官方 feed/fetch 和本机授权后 800 ms 环形缓冲。XiaoZhi 的单独 AFE 文件此次未能在线取得，沿用已核对的播放排空、自动模式与取消边界。

对照 LiveKit Agents 的 [Silero VAD 实现](https://github.com/livekit/agents/blob/main/livekit-plugins/livekit-plugins-silero/livekit/plugins/silero/vad.py)、[进程预热文档](https://docs.livekit.io/agents/server/options/) 和 [worker 源码](https://github.com/livekit/agents/blob/main/livekit-agents/livekit/agents/worker.py)（2026-12-12 查阅 main，未固定版本）。借用短脉冲与持续语音分开判定、保留前缀、预载超时和前台优先的做法。沿用本机 RMA e2afc2b-desktop-v1 和 [Tokio Mutex::try_lock](https://docs.rs/tokio/latest/tokio/sync/struct.Mutex.html)，不引入第二个音频所有者或额外推理框架。上述毫秒数是本项目参数，尚需真人使用数据校准。

## 实板证据

测试使用中文 Tingting 合成语音经 Mac 扬声器到真实 S31 麦克风。Mac 音量 6%，板上 38，唤醒阈值 80。记录播放命令、麦克风就绪、VAD 边沿、提交、ASR、播放回执和终态。afplay 进程起止不等于实际声波起止。未开启家庭历史记录，不能据完成回执证明转写逐字正确。临时证据位于本机 ~/workspace/temp/esp-bot/speech-1212/。

第一版实板 after-637dh_t0 在四秒安静期未误提交，提问时仍在播放进程返回前提交了 151 帧，被判过轻。normalized-fm493wkd 压缩动态范围后一次提交了 410 帧，命中预识别，设备提交到应声首次硬件写入 1123 ms，正文首次写入约 6 秒。两段正文播完恢复监听，下一句 no_speech。pause-vw1u70yg 未触发起音，keyword-x0roo0qc 完整语音唤醒未命中。上述数据属于加入四帧确认前的版本。另用同一问题的原文件直接测试本机 ASR，冷启动约 1 秒，三次热识别约 94–95 ms，转写正确。直接送文件未经过设备。

## 第一轮交付和验证（Mac 输出 6%）

Mac 已安装并运行签名包 ESP Bot Server.app，0.2.3，可执行文件 SHA-256 为 `9409f04dfb1ef784ae170d58c2ce7ca237d79f1e99aeb272dd499ea3bbf94b80`。原包在 ~/workspace/temp/esp-bot/installed-backup.TGMWEHvU/。S31 仅通过 app-flash 更新 0x10000 应用，校验通过，固件 SHA-256 为 `f7b4501353ce98bf881e20eea20ae293558ad3df6a37204bcd586dcc1c5604ee`，应用分区余 16832 字节。重启后已重连。

- recut-16qt4tq2、cut2-jkdf2aii、pause2-sn5u_a5u、repeat-24r7jv3f 四次 USB 激活均就绪。合成提问、故事请求和停顿 550 ms 的续说均未确认起音。各次改变的仅为测试文件的动态范围或播放器增益。无提交、无 Mac 播放，不能计作截断已修复或播放中断成功。USB stop 到 Mac 观察到 idle 依次约 123、85、35、133 ms。lastwake-119oiiqs 合成完整唤醒词未命中。
- expire-s155a9_j 全程无输入，未误提交，59982 ms 后自行退出。再次 USB 激活后约 166 ms 观察到麦克风就绪，按停约 39 ms 后回到 idle。以上是 Mac 端命令和事件的观测间隔，含串口和网络延迟，不是音频硬件测量。不能证明长期无卡死。
- 离线用实际 C 起音函数及 Worker._audio 输入两段 16 kHz 合成音，整体 RMS 依次缩放至 −30、−36、−40、−42、−45、−48、−51、−54 dBFS。前五档均达到两端能量要求，−45 时首次能量确认分别在 460 和 210 ms，后三档均未通过。这组样本不经过房间、麦克风、AFE 或 VAD，不能由此反推当前实板未触发的唯一原因。
- 执行 `./tools/check-functional-regression.sh`，本机 107 个场景通过、32 个未运行。固件 27、服务 303、core 105、Python 58、控制台 8、suite 23、配置 3、TLA+ 26，控制台和 IDF 构建通过。报告位于 ~/workspace/temp/esp-bot/regression/20261212T091956Z-hjuu_0h1/report.md。ListeningGate 复现 SingleClick.cfg 旧行为反例。按模型复跑可用 `./tools/check-tla-twins.sh firmware/ListeningGate`，另外两个模型为 protocol/UtteranceCommit 和 macos/ReplyTiming。无 CI。
- 下一项验收需要正常说话声压的近场声源。先核对整句首尾、停顿续说和追问，再在真实正文首次写入后停止、重新激活，检查迟到回执。声学唤醒可靠性、真人听感、连续对话、播放中打断和最终首声分布均未通过本轮验收。

## 用户提高 Mac 输出到 44% 后的复测

保持 S31 音量 38、唤醒阈值 80，不更改系统音量或静音。Tingting 普通话，语速 190，播放器增益 1。距离和朝向未测量。首声以设备提交到短应声首次写入的设备计时为准，首段正文以同一 Mac 上 device.turn.started 到非应声的首个 device.audio started 计算。两者都不包括用户说完到 VAD 结束、提交的时间。仅凭这些数值无法判断真人听感。

在 f7b45013 固件上实际记录到以下序列（临时目录同上）。

| 组别 | 结果 |
| --- | --- |
| raised-xk5dezqh | 完整唤醒成功。「企鹅为什么不怕冷？用两句话解释。」应声 840 ms，正文约 5.94 秒，两段都播完。追问北极熊能否见到企鹅，应声 937 ms，随后正文零帧失败，回到空闲。 |
| words-6ojtikqf、join-ed2hgqip | 完整语音唤醒漏检，改用 USB 激活。「请告诉我」和「树叶为什么是绿色的」之间插入 550 ms 停顿，一次提交 590 帧，命中预识别，短应声 1053 ms，正文约 6.40 秒开始并播完。说「今天先聊到这儿，拜拜」后应声结束回到空闲，没有手动 Stop。 |
| bodycut-moe8tv_z | USB 激活后讲企鹅故事，正文首写约 476 ms 后发本地 stop，约 176 ms 收到 cancelled，178 ms 观察到 idle。先到的 TCP 断开仅报 unconfirmed。再次激活 339 ms 后收音就绪，未见旧回答恢复。未主动播放下一条刺激时另有一次短 VAD 起音，停止时未提交，不能排除干扰。 |
| again-ody6z_gt | 再次完整唤醒，企鹅首问、北极熊追问、一加一共三轮，均完成正文并恢复监听。应声分别 819、1256、1044 ms，正文约 5.00、5.47、3.82 秒首写。 |

### 零帧失败与修复

raised 组同一流在 Mac 观测时钟 43988 ms 读到 USB ready，46151 ms 读到板端 failed（零帧），46360 ms 才记录服务端 ready 和 hardware_playback_failed。差约 2372 ms，包含串口、网络及服务调度的影响，尚不能分离根因。Mac 在 ready 前不会发送 PCM。板端原本从申请播放开始就计算两秒断流，可能在首帧有机会发出前退出。

对照 [ESP-IDF FreeRTOS 队列文档](https://docs.espressif.com/projects/esp-idf/en/latest/esp32s31/api-reference/system/freertos_idf.html) 和本机 6.1 queue.h 的 xQueueReceive 示例，单次等待超时仅意味着该次未取得数据。复核 [XiaoZhi 64fce18 音频队列与排空](https://github.com/78/xiaozhi-esp32/blob/64fce182127080bcb7854c13206dc37a60ccd217/main/audio/audio_service.cc#L740-L771) 的播放代次、清队列和在途输出判定。小呆使用 ready 握手和独立 PCM 流，不直接移植 Opus 队列。继续每 20 ms 检查，队列等待返回后复核播放编号、取消状态和最近入队时间。仅远端会话首帧期限从 2 秒放宽到 3 秒，正常来帧立即播放。本地声音、试听和开播后断流仍为 2 秒。真正无数据且无显式错误时最坏会多等约 1 秒，显式停止不需要等到超时。

固件实际判断函数回归覆盖 2372 ms 再加 50 ms 传输、刚好到期、超期、已开播与本地分支。运行 `./tools/check-tla-twins.sh firmware/PlaybackWait` 可复现 TwoSeconds.cfg 的旧超时反例。模型以半秒抽象等待，精确边界由 C 回归验证。

### 首帧修复上板和下一处等待

a9f5b148 镜像 app-flash 校验通过，完整本机回归 ~/workspace/temp/esp-bot/regression/20261212T095709Z-pzl5rj6o/report.md 通过。重连前的测试尝试被空闲检查阻止，没有发声。afterwait-0umxfve9 完整合成唤醒未命中。finaltalk-aiheyrfl 改用 USB 激活，叶子、企鹅、北极熊三轮均一次提交、命中预识别、播完并重听，未复现零帧故障。未人为注入网络延迟。官方 USB 预览的屏幕帧 lcd-4 与 lcd-5 显示了叶绿素反射绿光、羽毛与脂肪保温的回答，未获得第三问的可读屏幕帧。未保存摄像头图像。finalcut-930rseq7 完整语音唤醒成功，故事正文中 stop 到 cancelled 128 ms，到 idle 132 ms，再次激活到麦克风就绪 173 ms。

同一台 Mac 上从测试播放器返回到 VAD END 的观测差分别为 2194、4236、2275 ms，而提交到短应声只用了 1049、908、898 ms。企鹅问题播放进程退出后的两次麦克风采样，第一通道峰值为 88 和 129，AFE 仍报告 speech。仅能确认这些采样点安静，不能由两点推出中间每一帧都安静。保留这一组作为同音量和相同问题的对照。

复核 [ESP-SR VAD 配置说明](https://docs.espressif.com/projects/esp-sr/en/latest/esp32s3/vadnet/README.html)、S31 实装 2.6.1 的 esp_afe_config.h 和 [LiveKit Silero 连续静音计数](https://github.com/livekit/agents/blob/main/livekit-plugins/livekit-plugins-silero/livekit/plugins/silero/vad.py#L488-L530)。板上 vad_model_name 为空，使用 WebRTC VAD，头文件将内置 vad_energy_threshold 限定于配置 VAD 模型的情况。继续使用原 VAD 的正常结束事件，借用按连续音频窗口计数、续说清零的做法，不切换模型或更改被动唤醒。

对需要能量确认且已经起音的会话，在自动增益前累计连续低于 −48 dBFS 的原始样本。满 15360 个样本（960 ms）后，即使 AFE 还在报告语音，也可发送 END。强制结束和普通 END 都经过原来的 200 ms 提交等待及续说保护。−48 至 −42 dBFS 的轻声可以重新计时，不足以单独开启一轮。失去收音许可或重置时清零。明确补充及独立插话流程保留原有判断。此条件不对持续噪声提供固定时延保证，长时间低于该门槛的极轻声仍有被判为安静的风险。ListeningGate/StickyVad.cfg 保留持续静音不释放的反例。

### 最终上板与复测（Mac 44%，板端 38）

最终固件 SHA-256 `b1abc99d90ab1ab21f261b321dea55ea1ac4dd27e96f3985392de6549d064668`，仅应用分区写入并校验通过，余 16448 字节，已重连。Mac 仍为上文 9409f04d 版本。最终完整回归报告 ~/workspace/temp/esp-bot/regression/20261212T100434Z-ysu3oiil/report.md。107 个场景通过、32 个未运行，28 个固件测试、303 个服务测试、105 个 core 测试、58 个 Python 测试、8 个控制台测试、23 个 suite 测试、3 个配置检查、27 个 TLA+ 模型以及两个构建通过。未使用 CI。

以下时间为同一 Mac 上从 afplay 进程返回到收到硬件 started 报告的观测差，单位秒。应声为等待提示，正文为实际回答。前后各一个成功样本，不是平均值。前一版为 a9f5b148，后为 b1abc99d。语音素材、播放器音量保持一致，房间背景声未受控。两版都使用 USB 激活做问答对照。后版因干扰拆为两组，不能证明连续三轮均在后版通过。

| 提问 | 修改前应声 | 修改后应声 | 修改后正文首写回报 | 观察 |
| --- | ---: | ---: | ---: | --- |
| 请告诉我……树叶为什么是绿色的 | 3.47 | 1.49 | 7.49 | tailquiet-driu7z0m，550 ms 停顿，一次提交 428 帧，lcd-3.jpg 确认叶绿素解释，播完 |
| 企鹅为什么不怕冷 | 5.39 | 2.65 | 7.05 | tailpair-eg2g23f0，首次 END 后约 189 ms 又 START，一次提交 593 帧，lcd-9.jpg 确认保温解释，两段播完 |
| 北极熊和企鹅平时能见到面吗 | 3.48 | 5.45 | 9.78 | 同组追问，测试音播放前 220 ms 已起音，首次 END 后约 172 ms 又 START，约 3.44 秒才提交，ASR 另耗时约 1.20 秒，完成播放并恢复监听。没有屏幕语义证据 |

干扰与失败单列。tailtalk-18vr7wl3 在播放测试音之前约 950 ms 已起音，tailquiet 第二轮在企鹅问题之前约 828 ms 已起音。两次均在 afplay 返回约五秒仍未提交，脚本主动停止，分别约 97 和 43 ms 观察到 idle，未验证这两次不按停时的最终行为。持续背景声、误起音和重复 START 导致的慢响应仍需处理。两次超出脚本等待窗口都不能计作自动恢复。

tailcut-v_7q9r_9 用完整语音唤醒，故事问题提交到应声 848 ms，播放器返回到首次应声约 1.06 秒、到正文约 6.28 秒。正文开始约 463 ms 后发 USB stop，160 ms 收到 cancelled，166 ms 回到 idle。重新激活到麦克风就绪 168 ms，未见旧播放恢复，再按停约 31 ms 回到 idle。三版 44% 音量下实际播放完整唤醒词 6 次、命中 4 次，其中最终版本 1 次命中 1 次尝试，样本不足以估计可靠性。全程未改变系统或设备音量，测试结束已关闭临时预览、释放串口，设备在线空闲。未做声学打断、真人听感或长期稳定性验收。
