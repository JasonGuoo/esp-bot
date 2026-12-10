# 播报打断与睡眠唤醒：2026-12-04 实测，12-05 恢复记录

## 当前结论

**两个用户问题均未完成实板验收。** 自动回归通过不等于声音体验通过。
打断实验出现漏打断和自声误打断，不能默认启用。完整唤醒词在不同合成声线下
存在原生识别器漏检；尚无本次真人唤醒成功率证据。

使用本地 ESP-IDF 6.1、固定 ESP-SR 2.6.1、ESP32-S31 Korvo-1 和已安装的
本地 Bot Server。只写应用分区，保留配网、配对、模型分区和设备音量 38/60。
Mac 合成语音经扬声器进入真实麦克风的测试，与板上直接输入 PCM 的原生测试
分开记录。后者不经过麦克风，不能代表声学验收。

私有证据根目录：`~/Library/Caches/esp-bot/board-20261204/barge-sleep/`。

## 源码与可重复回归

- VAD 起始缓存送入完整词识别；长静音不提前消耗 MultiNet 有限窗口。
  实际 C 适配器回归和 `firmware/KeywordWindow` 覆盖起音顺序、静音、撤销、
  无效缓存。`DroppedOnset.cfg` 保留丢首帧反例。
- 实验性打断预先授权下一轮 token；接受时保留该 token 的起始缓存。
  旧播放回执不能结束新轮，Stop 后不能重放。已知缓存溢出、授权前已经开口、
  参考信号不可用期间的语音不能作为完整问题上传。运行时、真实缓存和门控 C
  回归与 `protocol/InterruptCapture` 配套；模型增加尾音到达后请求重试的分支。
  `DroppedPrefix.cfg` 的反例检查退出 12，日志 `prefix-counterexample-final.log`。
  **这条实验路径没有端到端声学通过，生产配置保持关闭。**
- AEC 实验发生过 ESP-DL SIMD 访问异常：视觉任务栈落在 RTC RAM。改为静态
  DRAM 视觉栈和内部 DMA RAM 音频栈，并显式绑定 Core 1。固定 IDF 本来有 PIE
  首次使用时迁移到 Core 1 的机制，因此不能把原故障简单归因为核绑定。
- FD 配置使用完整 `AFE_TYPE_FD`、`AEC_MODE_FD_LOW_COST`、MRNN。FD 上关闭
  WebRTC AGC 后，实板音频处理从约四分之一产出恢复到接近输入采样量。
  普通 SR 路径保留 AGC。日志检查新增吞吐、安静近满幅输出、栈位置及双路推进检查。
- 完整回归暴露了现有 Stop 测试的夹具竞争：PID 文件已创建但还没写完。
  改为完整写入临时文件后原子发布，保留真实子进程取消与代际隔离断言。

## 整机真实声音结果

| 实验 | 观察 | 判定 |
|---|---|---|
| 原连续对话镜像，三声线完整词 | 待机 1/3、黑暗睡眠 0/3 | 基线漏唤醒 |
| AEC SR_LOW_COST、旧任务栈 | 首次启动约 9 秒视觉 SIMD 崩溃 | 失败，不能当成用户原故障原因 |
| 动态内部栈 | 不再崩溃，但视觉申请内存失败 | 失败 |
| 静态视觉栈、SR_LOW_COST / NLP_OFF | 双路推进；无插话月亮问题发生自声打断 | 声学失败 |
| SR 创建配置混用 FD 模式 | 安静原始输入约 50–60，AFE 持续近满幅，VAD 不结束 | 失败；仅固定核没有解决 |
| 完整 FD + MRNN + WebRTC AGC | 月亮问题完成；故事中插入苹果问题未打断；输出吞吐不足 | 失败 |
| 完整 FD、关闭 AGC | 68 秒启动检查通过，输出接近输入；无人插话播报完成；苹果插话仍未触发 | 运行正常不代表打断通过 |
| 单独残留能量门槛和短间隔容忍 | 月亮负例通过，但下一轮故事的 ACK 在计划插话前触发打断 | 自声误打断，失败 |

`fd-gate-run/early-input-math-result.json` 另一次尝试先遇到 `audio_too_quiet`，
最初提问与重试提示重叠。这不是计划中的正文插话试验，也不能混作纯回声负例。
后续 `math-result.json` 才记录初始问题已理解、计划插话尚未发出时的误打断。

睡眠日志中 camera=0，但麦克风和 AFE 计数继续推进，并出现完整词命中。
这排除了“睡眠必然关闭麦克风”的简单解释，**没有证明真人漏唤醒已解决**。
早期三声线脚本只在一组开始确认状态，后续逐声线状态需逐次重新确认；不把
这些小样本比例当成可靠准确率。更新后的逐次检查入口保留在 `fd-gate-run/wake_compare.py`。

## 原生识别器隔离对照

独立应用使用同一板和已烧录的 `mn7_cn`，直接输入 16 kHz 合成 PCM，排除
麦克风、播放回声、睡眠状态机和网络。源码、构建目录和输入在 `native-probe/`；
`main/main-benchmark2.c` 是第二次测试源码，日志 `native-probe-result2.log`。

共 54 组：Tingting/Eddy/Flo 完整词及单名、近音、无关句；每个输入使用
1、0.1、0.02 倍幅度，分别测试 80%、60%、40% 原生阈值。

- Tingting 的完整词三档幅度、三档阈值均命中。
- Eddy、Flo 的完整词在全部组合中漏检，包括直接输入干净音频和降低阈值。
- 三个负例在这组测试中均未命中；这不是实际家庭背景噪声误唤醒率。

因此这些声线的漏检至少一部分位于原生识别环节，不能仅靠恢复追问窗口、
提高扬声器音量或降低阈值解决。该结论仅适用于这些合成样本，不替代真人取样。
生产唤醒阈值仍为 80，完整词仍只有“小呆小呆”。

## 原生 AEC 与 VAD 对照

采用 Espressif 官方 far/near 音频的前 32 秒，分别调用直接 AEC 和 MRNN AFE。
直接 FD_LOW_COST 与完整 AFE 的分块输出能量一致；前 24 秒回声主导段的
抑制量约 17.6–24.5 dB，残留部分区间仍达到约 -42.6 dBFS。
FD_HIGH_PERF / VERYAGGR 的对照也不能把这个结果当成设备声学通过。

进一步把实际 `barge_gate.h` 接到同一官方 AFE 输出，对 VAD 和 WebRTC NS
做四组对照（`native-probe-result3.log`）：

| VAD / NS | 前 24 秒门控触发数 | 后 8 秒触发数 |
|---|---:|---:|
| 模式 1 / 关闭 | 5 | 0 |
| 模式 3 / 关闭 | 3 | 2 |
| 模式 1 / 开启 | 4 | 0 |
| 模式 3 / 开启 | 1 | 2 |

这些是诊断触发次数，不是对话成功率；触发按连续 VAD 段去重。
所有配置都留下纯回声触发反例，因此**没有选择任何一组作为已验收修复**。
后续需同步核对真实麦克风、参考和处理后音频的时序，并验证双讲判定；不能
继续把固定残留能量门槛当成人声/回声分离器。

## 本机完整回归

最终生产源码修改后运行：

```sh
./tools/check-functional-regression.sh --report-dir "$HOME/Library/Caches/esp-bot/board-20261204/barge-sleep/regression-delivery"
```

结果：83 个自动场景通过、31 个外部或延期场景 `not_run`；19 个 C 程序
（ASan/UBSan）、227 个 server、91 个 core、36 个 Python、6 个 console、
19 个 TLA+ 模型及对应实现检查；前端和默认 ESP-IDF 构建通过。未使用 CI。
实板失败保留在上文，不由本机通过覆盖。源码仍为未提交工作区。

## 恢复记录

2026-12-05 已从原生诊断应用恢复默认正常固件，应用分区写入及哈希校验成功。
App 已重新显示一台认证设备，官方 USB 调试已重新连接；固件 ELF SHA-256 为
`ce9becfee355c86d86e74b1377c59033e5cdc2a3602f912daa0e91b8536a431e`，
与恢复镜像描述符一致。App 实测音量仍为 38/60、未静音。
恢复后官方 USB 收到 13 帧，校验/同步异常为 0；设备约 50–52 秒日志显示
`idle / conversation=none / wake=1 / audio=1 / camera=1 / secure_link=1 / fault=0`，
采集、AFE 和相机计数继续推进，AEC=0。此项仅验证恢复与运行，不是语音验收。
恢复应用镜像 `delivery-halfduplex.bin` SHA-256：
`d3475027a8b224ca3ebb4d08366de996b27d0ea9474a019a86badeb4cc35fddf`。
保留连续追问，AEC/barge-in 实验开关关闭，**所以任意播报中语音打断仍不可交付**。
Mac 测试输出音量已从 48% 还原 13%；设备音量维持 38/60。

## 官方依据

- [Espressif AEC、NLP 和测试音频](https://docs.espressif.com/projects/esp-sr/en/latest/esp32s31/acoustic_echo_cancellation/README.html)
- [VAD 起始缓存](https://docs.espressif.com/projects/esp-sr/en/latest/esp32/vadnet/README.html)
- [S31 FreeRTOS SIMD 要求](https://github.com/espressif/esp-idf/blob/master/docs/en/api-reference/system/freertos_idf.rst)

## 12-05 同步 main 后的复核

已快进同步 `origin/main` 到 `874cd2eec325cf1865770b928248d8f483a19e32`，
整合 #42 的板级配置、唤醒许可与模拟场景测试，保留本地连续对话、起音保护和
实验性打断改动。合并前完整备份保留于 Git stash
`370c1619725a8abd26bd90ed5705560021de1f33`；没有提交或推送本地修改。

`tools/test-fast` 通过；随后完整 `./tools/check-functional-regression.sh` 退出 0：
86 个自动场景通过、31 个外部/延期项 not_run。suite 23、firmware 26
（22 个 C 程序及 4 项场景/检查）、config-lock 3、Server 228、core 91、
Python 36、console 6、TLA+ 19；前端与 ESP-IDF 构建通过。
报告：`~/Library/Caches/esp-bot/regression/20261205T042046Z-pn550psj/report.md`。

没有将同步后的镜像重新刷板，也没有新的真人声学验收。旧实板失败不因本机
回归通过而改变。未解决问题、失败尝试、版本边界及接手验收条件已发布为
[issue #43](https://github.com/JasonGuoo/esp-bot/issues/43)，关联 #27、#34、#33、#36。

## 12-05 官方文档与例程复核：可验证的突破口

结论：找到一个已在本机真实 helper 上复现的时序盲区，以及两条有官方实现支撑的验证路线；**没有新的声学通过，不能宣称问题修复**。

### 1. 先解开“能缓存起音”与“允许确认打断”的耦合

当前实验路径在 `bot_audio.c` 等参考信号稳定 300 ms 才令 `playback_reference_valid=true`；`capture_interrupt_frame()` 又以该状态决定能否保留下一轮起音。若人声在此前开始，实际 `bot_interrupt_prefix_step()` 会持续报告前缀丢失，直到下一次完整起音。因此 AEC 本身改善，也不会自动消除这个抢话盲区。

本机用实际 `barge_gate.h` 运行 ASan/UBSan 诊断：同一未来 lease → 参考尚未就绪、人声开始 → 参考就绪、人声继续 → 短暂安静 → 新起音。前三步保持 lost，只有最后新起音才恢复；既有 `test_barge_gate.c` 也通过。这个探针验证的是门控逻辑，不模拟或证明 AEC 效果。

[官方 AFE 文档](https://docs.espressif.com/projects/esp-sr/en/latest/esp32s31/audio_front_end/README.html)要求把 VAD 起始缓存接到正文之前；[GMF 正式实现](https://github.com/espressif/esp-gmf/blob/9a7e354b6353c404d1d7c363adfff876495bb007/elements/gmf_ai_audio/src/esp_gmf_afe.c)同时保留 VAD cache 和可配置输出延迟缓冲。

**建议的最小改动方向（尚未实施）：** 在已授权会话及未来 token 范围内，分开“有界保留候选起音”与“参考健康、双讲确认后停止旧输出”。参考不可信的片段不能直接作为已消回声的新问题上传；无法恢复完整问题时必须重试。改动时同步更新 InterruptCapture 孪生和起音/失效回归，不简单删除 300 ms 保护。

### 2. 使用官方声学测量路线，先查参考链路

[Espressif FAQ](https://docs.espressif.com/projects/esp-faq/en/latest/application-solution/audio-development-framework.html)明确建议在 AEC/唤醒效果差时先用 Audio Analyzer 检查录放链路。已读取其[配套应用](https://github.com/espressif/esp-adf/blob/2b8890b75418005842356cba6df25b16543fd4b4/adf_examples/checks/esp_audio_analyzer_app/README_CN.md)和 [GMF aec_rec](https://github.com/espressif/esp-gmf/blob/9a7e354b6353c404d1d7c363adfff876495bb007/elements/gmf_ai_audio/examples/aec_rec/README_CN.md)。

本地固定 ESP-SR 头文件已有 `AFE_DEBUG_HOOK_MASE_TASK_IN`、`AFE_DEBUG_HOOK_FETCH_TASK_IN` 和 `output_playback_channel`。可复用这些边界，明确区分原始 mic、真实 DAC reference、AEC/AFE 输出，并以采样序号检查错位、削波、吞吐及起始收敛，而不是只看 VAD 和峰值。

**适配限制：** 官方 Analyzer README 的板列表有 S31-Korvo-1，但兼容 IDF 文本仍写 5.4/5.5，依赖多为浮动版本；最新 Board Manager 已使用 codec_dev 2.0 标签，当前工程是 1.5 系列。aec_rec 示例默认其他 Korvo 板的 `RMNM`，不能覆盖本机已核对的 M/R/M/N 时隙。推荐先复用测量接口到隔离实验，整套升级 GMF/codec 的复杂度和回归风险更高。

### 3. 完整词唤醒应做专用 WakeNet 对照，不能靠改词表冒充模型

[官方 MultiNet 流程](https://docs.espressif.com/projects/esp-sr/zh_CN/latest/esp32s31/speech_command_recognition/README.html)把命令词识别放在唤醒后；当前连续 MultiNet 回退与该主路径不同。核对[固定版本模型表](https://github.com/espressif/esp-sr/blob/bb552f1a559396a17681299cb3e199a0f1a4520a/wakeword_list.md)未找到“小呆小呆”，不能启用其他关键词冒充它。

[官方定制流程](https://github.com/espressif/esp-sr/blob/bb552f1a559396a17681299cb3e199a0f1a4520a/docs/en/wake_word_engine/ESP_Wake_Words_Customization.rst)支持 TTS/真人样本定制，需要取得实际模型后再验收。作为长期路线更符合用途，但有外部模型交付依赖；短期仍需对现有 MultiNet 做真人、合成音、负样本与逐次睡眠状态对照。没有更改唤醒词或阈值，没有联系供应商或产生定制费用。

### 本轮范围与下一检查点

推荐顺序：**同步参考/麦克风测量 → 修正已授权起音缓存边界 → 正负双讲对照；专用 WakeNet 模型准备独立推进。** 每条必须能分别回答“检测没触发”“音频前缀没保留”“参考/回声不可信”，不能再以一次成功问答代替。

只完成官方资料/示例源码对照和本机门控诊断，没有修改产品实现、烧录、运行新声学测试或 GitHub CI；不重复用上一轮完整回归给这次未实施方案背书。原生官方样例和资料固定到缓存 `official-review-20261205`；诊断源码为 `reference-onset-probe.c`，尚未纳入产品回归集。

## 12-05 开发与第二轮实板回归

本轮按官方 VAD 起始缓存要求实施了候选起音/打断确认分离：已有未来授权且
参考新鲜时可以缓存；确认打断仍等待 300 ms 稳定。参考削波、读阻塞、断流或
播放停止使缓存的可信前缀失效。`reference_gate.h` 的实际 C 回归和
`InterruptCapture` 孪生保留早起音反例 `LateReference.cfg`；旧丢首词反例仍运行。

首次实验镜像 SHA-256 `f0cc9bff41fcba5966ae18cd06cdab005bd38dce5755717241e8d87d4e4a170b`。
使用设备真实麦克风/外置扬声器、本机 Tingting 185 字/分钟合成输入，Mac 输出
临时从 13% 调到 48%、afplay 1.1，设备保持音量 38。只刷 0x10000 应用区。
没有改配网、模型或数据分区。证据保存在本机私有缓存 `voice-20261205/`。

| 声音场景 | 第一次实验结果 |
| --- | --- |
| 热汤为何变凉，问完后保持安静 | 自己的短回应触发 barge.in，随后 capture.overflow；负样本失败 |
| 小狐狸坐火车故事中改问饼干算术 | 前一失败后 session_busy/播放超时，没进入插话阶段；未执行目标动作 |
| 候鸟迁徙解释中问鲸鱼为何浮出水面 | 第二段播报后 1.2 秒发问；触发打断，但 prefix overflow、反复 session_busy，完整插话没有进入 ASR；失败 |

实板首次串口采集存在 17 个无效包，设备日志报告 dropped_logs=118；因此不以
事件缺失证明不存在故障。Mac 控制台仍显示完整候鸟原问原答，没有鲸鱼新问题；
不能把旧 turn.completed 当作新问题通过。安装的 Mac App 仍是源码基线
`24d1fe550495`，可执行文件 SHA-256 `2b82a033ad7f91564ea1640de22d3f54f231531fbc46755ff09f786de278bfb6`，
本机源码测试覆盖的是同步后的工作树，两者不得混称。

### 从实板失败新增的传输修复

非正常播放结束会先转入 WAIT_NEXT；起音失败又立即准备 follow-up 的情况下，
旧判断把它当成正常播完，跳过 assistant.cancel。Mac 的旧生产者仍在，下一次
输入被拒为 session_busy。现在 cancelled/failed 的当前硬件回执会锁存
`cancel_before_next`，直到旧轮取消已经发出才能打开新输入；迟到 DONE 不清除它。

真实 `turn_handoff.h` 序列回归和新增 `protocol/PlaybackRetry` 检查正常播完、
取消与重试的两种先后顺序、旧回执、发送失败及 Stop。`MissingCancel.cfg`
必须重现 NoBusyRetry 反例；对应自动场景 BOT-115。声学误判与前缀丢失仍需
单独验证，这个修复只针对连锁失去响应。

### 第二版复测：取消恢复有效，但发现跨重试的尾句泄漏

第二版实验镜像 SHA-256 `f517a0fb1493f3a1690d82b0cf00201d2a0230a5dce46b1c0890570ac17b7a6a`，
设备上报 ELF `97672418181de8223f7e37a22f7667d6aa249ad63b5e1e1aab5b7781936bf212`。
重复热汤负例仍自声误打断，但这次没有观察到 session_busy 或连接重建，随后
狐狸故事问题被理解并开始播报；饼干插话也触发了停止。这仅证明这一组的恢复路径改善。

**语义验收失败，不能被完成回执覆盖：**

- 实际输入：「等一下，我有九块饼干，给弟弟三块，再吃掉两块，还剩几块？」
- Mac 控制台实际 ASR：「给弟弟三块，再吃掉两块，还剩几块？」
- 实际回答：「如果原来有五块，给弟弟三块后再吃掉两块，就一块也不剩啦。」

原中断轮已经报告 prefix overflow；自动重试却将仍在继续的同一句话尾巴当成
新起音。已在音频 owner 新增跨 token/AFE reset 的 incomplete-input guard：
明确丢失前缀时锁存，阻断新缓存、PCM 上传与收音就绪，直到重新观察到原始
能量和 VAD 均安静的 300 ms 有效样本。不能用等待时间、重置产生的空帧或
采集停顿解除。随后才允许新的起音；提示说明没听全并请重说完整问题。

该缺陷的实际 C 回归覆盖继续说话、重置 VAD 的假静音、短暂停顿、停滞、
无效采样和真实安静后的新起音；`InterruptCapture/RetrySuffix.cfg` 重现
删除该保护后的 WholePrefix 反例。它保证声学边界处理，不保证长停顿一定是
一句话的语义结束。仍需检查实际 ASR 和真人行为。第二版日志有 9 个无效包。

第三版包含该保护；以下最终验收记录不得用第二版的通过回执代替。

### 第三版实板：仍未达到可交付声学效果

实验应用 SHA-256 `251652dfcc6a4a538d37035f6ebaae50d5252acd553eb6096467db78c0ab89df`，
实板上报 ELF `2d13ee09f8865d15b149771a2f6a3d3056024ac8f39fdea55d7338d84527f64d`。

- 热汤负例仍发生自声误打断，甚至有新的 turn.understood；完整前缀保护不能
  把残留回声变成真实用户输入，不能开启生产默认。
- 狐狸故事中的饼干插话触发 barge.in 和 capture.overflow。原句尾部没有在
  重说之前产生 turn.understood，跨重试拦截在这一次起效。
- 自动探针等到设备 mic/link ready 再重说完整问题，但重说开始后约 150 ms，
  服务端发出 audio_too_quiet，随后播放失败提示；重说与提示重叠并再次打断。
  最终 ASR 与饼干问题完全不符，回答只是澄清那句错误文本。**整条恢复测试失败**，
  不能用 completion_candidate=true 或一次尾句被挡住判通过。
- 第二、第三版试验窗口没有再观察到 session_busy；这只覆盖本次短样本，不是
  所有取消路径的实板保证。串口仍可能丢包，实际问题文本以 App 观察和服务日志互证。

这次没有继续凭能量门槛试错；仍需同步测量真实 mic、DAC reference 与 AFE
输出，解决回声/双讲区分，以及前台就绪与迟到失败提示的交接。没有完成专用
WakeNet 交付或真人声学验收。实际声音的交付标准继续不通过，#43 保持 open。

### 最终本机回归

全部源码与测试调整后再次运行 `./tools/check-functional-regression.sh`：
87 个自动场景通过、31 个外部/延期项未自动验收；suite 23、firmware 27
（23 个 C 程序 + 4 项场景/检查）、config-lock 3、Server 228、core 91、
Python 36、console 6、TLA+ 20，前端和本机 ESP-IDF 构建通过。
报告：`~/Library/Caches/esp-bot/regression/20261205T050427Z-w5nuset7/report.md`。
中途更改错误提示后有一次旧文案断言失败，更新其真实行为断言后完整重跑通过；
没有隐藏失败或将旧通过报告套到新源码。未运行 GitHub CI。

### 正常镜像恢复、连续对话与唤醒对照

已刷回本轮正常应用（AEC/barge-in 均关闭），保留连续追问。
应用 SHA-256 `1f67c86574aa05de29cb2df5223e7ac8069acc3f91728d2156a6c4370e89c6e7`；
设备实际报告 ELF `18b84ed412fee738f38de89db63a971ef2fb6ddff39c81b8dcaee4e4d4923374`。

1. 默认入口只喊一次完整词：Tingting 185 字/分钟（场景语速）未进入监听，
   该次失败保留在 `normal/conversation/`，没有用重试覆盖。
2. 另启 `--manual-first`，明确隔离唤醒问题，随后不再唤醒。8 个不同问题使用
   Tingting / Eddy / Flo，165–205 字/分钟，交错停顿：肥皂泡、黑屋追问、
   彩笔分配、人数改口、英语、创意命名、儿童误食安全与道别。
3. 前 7 轮的理解/播放完成/重新监听回执全部通过；完成播放到服务端监听回执
   为 44–179 ms，**不是实测麦克风就绪或真人体验延迟**。安全问句在 App 中
   核对了完整 ASR 和明确拒绝喝洗洁精的回答。没有逐条人工评审其他 6 轮语义。
4. 第 8 轮 ASR 完整识别「今天聊完了，拜拜。」，回答也告别，但没有关闭会话；
   整套 8 轮结果为 **failed（7/8）**。源码定位为 `flow::closing` 未包含
   「聊完了」。已新增该完整告别片段及否定/询问/提及的实际实现回归；
   `ConversationClose` 的语义状态迁移未改变，复跑既有孪生。
   **该 Mac 源码修复未更新到当前运行 App，实板道别仍待新 App 验收。**

完整词状态对照：每次先确认新的 idle/sleeping 日志，使用相同 Mac 音量 48%、
afplay 1.1、设备音量 38。每种声线在每个状态只做一次，不能推断真人准确率：

| 声线/语速 | idle | sleeping |
| --- | --- | --- |
| Tingting / 165 | 命中 | 命中 |
| Eddy / 185 | 漏检 | 漏检 |
| Flo / 200 | 漏检 | 漏检 |

其中 5 个窗口可见关键词计数推进；Eddy/sleeping 窗口缺少关键词计数日志，
不能由缺日志推导识别线程停止。普通镜像整段串口记录有 24 个无效包。
灯光模拟已关闭，测试会话已停止，Mac 输出恢复原值 0.129999965（13%）。
官方 App USB 预览已接回：8 帧、0 校验异常的短窗口；认证 WSS 在线，idle、
wake=1、audio=1、camera=1、fault=0、AEC=0，设备音量 38/60 未静音。
此恢复检查不等于唤醒或打断验收通过。

道别源码修正后，最后一次完整功能回归也通过：
`~/Library/Caches/esp-bot/regression/20261205T052150Z-_va3rlke/report.md`，
87 自动场景、31 未自动验收；Server 增至 229 项，其余为 firmware 27、
core 91、Python 36、console 6、TLA+ 20，前端与 IDF 构建通过。
这是最终源码报告；不改变以上声学失败和 Mac 修复未部署的状态。

### 12-05 晚间：答完直接追问与“脑袋卡住了”

用户确认发生在回答后直接问下一句。当前运行仍为正常固件 ELF
`18b84ed412fee738f38de89db63a971ef2fb6ddff39c81b8dcaee4e4d4923374`，
AEC/barge-in 关闭，Mac App 可执行文件 `2b82a033ad7f9156…`。本轮没有修改或
刷写产品固件，不能宣称修复该提示。

在同一真实设备和当前服务执行了 12 个合成语音问题：树叶追问、积木数量
改口、英语借铅笔、企鹅/鸵鸟、古代保存食物及小鸭故事。三种明确指定中文
的系统声线，165–205 字/分钟；每个输入先验证实际 PCM 时长与能量。
成功轮不重新唤醒；第 9、10 轮之后的人工控制等价 Stop/wake 恢复明确记录。
证据：`~/Library/Caches/esp-bot/stuck-20261205/continuous/`，原始结果不覆盖。

- 本轮未捕获 firmware `request failed`，没有复现目标字面提示。因此不能
  把历史实验固件的 `session_busy` 当成本次用户故障的已证实根因。
- 第 3 轮播放器退出到新的音频开始回执约 18.76 秒，ASR 耗时仅 144 ms；
  设备 utterance.started 到 utterance.ended 为 23.576 秒，而实际输入
  播放进程仅持续约 5.487 秒。主要滞留在录音结束/提交之前。
- 第 3 轮输入“有二十块积木，拿走七块，再拿回两块，还剩几块”，保存的
  设备帧却回答“如果十块里丢了七块，又拿回两块，那还剩五块”。语义失败；
  尚未取得该轮完整 ASR 文本，不能断言是 ASR 还是模型改错了数量。
- 第 9 轮回答完成后、无人再次提问的窗口出现 `audio_too_quiet`。第 10 轮
  截止期限内没有完整完成回执；均保留为失败。其余完成回执不代表逐句语义通过。
- 这些数值是播放器/服务端回执代理，不是空气声学测量；11 个有开始回复
  的样本不足以报告可靠 P95。正常固件关闭打断，本轮不是打断验收。

测试工具另修正三处证据缺陷，并加入实际解析器回归：
1. 明确选择中文 Eddy/Flo，检查实际生成的 PCM，拒绝只有 11 ms 的空输入。
   下午新增脚本首轮两条无效音频作废；此前 12-05 上午的长对话和唤醒样本
   已使用中文完整声线且文件时长正常，不受此错误影响。
2. Server 日志轮转后跟随新文件，先排空旧文件；不能把停止读取当作设备无响应。
3. 以新输入之后的 device.turn.started 关联理解与完成；允许 ASR 在播放器
   尾部静音期间返回，但不能把旧问题迟到的 ASR 当成插话回应。第 9 轮因此
   单列 reassessment.json；原始结果与无人说话时的失败均保留。

没有改变产品状态机，因此不新增产品 TLA+ 模型；完整门禁复跑现有孪生。
本轮继续需要真人复现目标提示并对照同一窗口的 request_error 具体代码。

## 12-05 晚间追加：清晰中文、唤醒与长对话复测

用户要求继续自主多轮实测，并指出必须触屏后才能说话。本次仍使用正常半双工镜像
（ELF `18b84ed412fee738f38de89db63a971ef2fb6ddff39c81b8dcaee4e4d4923374`），
没有再次刷实验 AEC 镜像，没有改变板上 38 音量或唤醒阈值 80。
Mac 测试输出使用内置扬声器、未静音、临时 48% 音量；结束恢复此前约 13%。
所有输入指定完整中文声线，并验证实际 16 kHz PCM 非静音且时长合理。此检查不等于真人听感验收。

### 唤醒矩阵（实际执行，未通过）

私有证据根：`~/Library/Caches/esp-bot/stuck-20261205/`。
`wake-rounds/`、`wake-remaining/` 保留逐项输入、USB 元数据和结果；
`wake-reassessed.json` 使用仓库 `wake_probe.py::assess` 重新核对事件。
24 个场景另有一次前置状态未满足的尝试，不能隐藏重试记录。

| 前置状态 | 完整词 Tingting 145/165/185 | 完整词 Eddy 145/165/185 | 完整词 Flo 145/165/185 |
|---|---|---|---|
| 待机 | 3/3 触发关键词事件并激活 | 0/3 | 0/3 |
| 睡眠 | 0/3 | 0/3 | 0/3 |

这是该设备、位置和三种合成声线的小样本结果，**不是家庭真人唤醒准确率**。
三种负例为单独“小呆”、相似名“小明小明”、普通搭积木谈话；待机三项保持安静，
睡眠两项保持安静，睡眠单名样本期间出现 `touch.wake`，标记受干扰/not_run。
不能把这个触屏样本记作关键词误唤醒或成功唤醒。部分失败窗口内关键词推理计数持续增加，
说明不能把本轮所有漏唤醒都归因于睡眠关闭麦克风。另有测试音开始前的 `wake.detected`，
没有保存普通唤醒前录音，无法据此判断声源。

本次复核了官方 [S31 MultiNet 文档](https://docs.espressif.com/projects/esp-sr/en/latest/esp32s31/speech_command_recognition/README.html)
以及缓存的官方 `cn_speech_commands_recognition` 示例；官方组合是 WakeNet 唤醒后进入 MultiNet 命令识别。
项目目前使用完整词的 MultiNet 回退，不能等同于专用唤醒模型。
[官方 TTS 训练申请说明](https://github.com/espressif/esp-sr/issues/88)提供定制模型路径，
但本机没有已交付的 S31“小呆小呆”专用模型，本轮没有替换模型分区或向厂商提交申请。

### 已定位的不同失败路径

- `clear-camping-01`：播放约 7.87 秒的问题，设备持续报告 utterance active，约 29 秒后
  `brain_secure: Speech capture timed out`，会话退出，没有形成新回答。实际麦克风输入期间
  dbfs/peak 明显变化；Mac 默认输出为内置扬声器且未静音，不是静音文件被算作已测试。
- `clear-camping-02`：“那用手电筒照着被子，会不会也着火？”实际屏幕回复却在询问
  “谁发了鸡蛋羹”；回执完成不能算语义成功。屏幕图保留，OCR 仅作检索，已看原图确认。
- `clear-school-07`：“古人没有天气预报，怎么猜明天会不会下雨？讲三句话。”
  日志明确为 `brain_core skipped: tool_request` → 两条 `harness_route_skipped:
  credential_env_missing` → `all_routes_unavailable`。源码 `fast_core.rs` 把“天气预报”
  放在无条件工具关键词中。该轮原计划插话，但未进入合格目标播放，插话没有送出，不能记作打断验收。
  这是工具路由及当前 App 凭据依赖，与唤醒漏识别、收音封口超时分别记录。

本轮仅增加/改进回归工具与场景，未声称已修复上述产品故障。`wake_probe.py` 保留
关键词事件 + runtime 激活双重判定、触屏干扰排除、负例必须有推理运行证据；
`interrupt_probe.py` 增加测试中触屏不能算自动响应成功的回归。

### 24 轮清晰中文实板结果与同音频 ASR 对照

`clear-followup/report.json`：24/24 执行，19/24 仅满足传输候选条件，20 轮观察到完整新回答，
整套 **failed，语义未全量验收**。三组各八轮；每组首次显式激活，组内原则上直接接话；
另四次失败后的 stop/wake 恢复全部单独记录，不算连续会话成功。

失败分布：露营 01 收音超时；课堂 07 工具路线凭据缺失且插话前提未到达；课堂 08
`audio_too_quiet` 且无完整新回答；兄妹 01 在恢复成功前先发生 `audio_too_quiet`，不得抹去失败；
兄妹 06 实际在播放中送出“等等，先停一下，我想换一个问题”，没有 `barge.in` 或完整新回应，
随后仍播放原问题的答案。两项计划插话只有一项实际送出，不能宣称两次打断均已测。

20 个有新回答且有时序的样本，输入播放器退出至新音频 STARTED 回执的中位数 5176 ms、
最大 14070 ms；这是主机回执代理时延，不是空气端测量，也没有把失败样本从总失败数中删除。
屏幕抽查发现答非所问，也看到正确的饼干改口、英语借橡皮、拟人/比喻与月亮解释；
拒绝帮忙骗弟弟、劝孩子先告知家长并陪同外出的回复符合这两项安全意图。
屏幕只保留当时可见的一段，不能据此宣称所有完整回答或实际扬声器清晰度均通过。

实板播放结束后，把 **同一批原始输入 WAV** 直接送入安装 App 使用的真实本地 worker，
沿用其 `rma_qwen` 配置、环境和模型；没有启动第二个声音播放任务。
`direct-asr.json` 保留 24/24 成功转写及质量统计。人工核对转写主体内容均对应脚本；
仍存在“知教/只教”“语/雨”“咪咪/米米”等同音字误差，不宣称逐字全对。
关键失败对照 `clear-camping-02` 直接转写为“那用手电筒照着被子，会不会也着火？”，
没有变成实板回复中提到的“鸡蛋羹”。这把该反例的重点缩小到声学收音、截取/传输、
实板音频进入 ASR 的路径；仅靠输入 TTS 文件或直接 ASR 正常，不能进一步断言具体哪一层损坏。
这不是通过录制或上传正常唤醒前音频取得的证据。

采集结束时 USB 解析器累计 131 个无效包，保留这一限制；没有用单个事件缺失单独断言内部根因，
也没有把 USB 主机时刻减去设备时刻计算延迟。自动播放、私有串口采集已结束，Mac 音量确认恢复
约 13%，板上音量未改。“脑袋卡住了”这句通用提示本轮仍未取得同次确切错误码。

最终完整本机回归：`./tools/check-functional-regression.sh` 已运行完成；报告
`~/Library/Caches/esp-bot/regression/20261205T114814Z-r3wkz236/report.md`。
88 自动场景 passed、31 验收场景 not_run；54 Python、229 server、91 core、20 TLA+ 检查、
固件 host 与本机 IDF/console 构建均通过。未运行 GitHub CI。这里的自动通过不替代本节实板失败。
所有未解决项及逐轮复现已追加到 [issue #43](https://github.com/JasonGuoo/esp-bot/issues/43)，保持 open。
