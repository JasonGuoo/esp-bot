# 收音失败不再播报：2026-12-05

按用户要求，删除低音量、空白转写、过短录音的“没听清/声音有点小，再说一遍”语音池。`voice_lines::failure_line` 对 `asr_no_speech`、`no_speech`、`audio_too_quiet`、`audio_too_short` 返回 None；网关在调度前判断，跳过失败语音准备、TTS、呈现租约和播放，也不把失败输入用于后台任务结果的交付决策。真实模型或服务故障仍按原策略反馈。

会话控制沿用已有协议：第一次直接返回规范化的 `asr_no_speech` 错误，设备可准备一次追问；第二次连续失败发 token 绑定的 `session.expired/asr_retry_exhausted` 安静结束。有效输入或新激活重置预算。不是无限静默录音，也不是解决麦克风低音量、VAD或打断故障。无需改动固件，屏幕仍可以显示既有错误字幕。

回归：真实TLS网关覆盖解耦/兼容、live/非live四种组合，每组先后提交三次过短PCM并重新激活；缓存旧提示音也不能产生presentation.segment、audio或presentation_pending；第一次立即返回错误，第二次到期，新激活恢复一次重听。语音策略测试覆盖四类错误及带详情的错误字符串；真实prepare_failure测试确认无模型worker也直接返回None，同时保留其他故障的有效语音准备回归。

新增 `macos/SilentInputRetry` TLA+ 孪生，覆盖静默失败、有限重听、有效输入复位、Stop/新激活与迟到完成。`SpokenFailure.cfg` 保留旧行为产生失败语音任务的反例。模型不验证实际收音或声音大小。

定向实现与模型检查已通过。最终完整回归报告 `~/Library/Caches/esp-bot/regression/20261205T140327Z-amwp11tn/report.md`：92个自动场景通过，32个独立验收/暂缓项not_run；236个Server、94个core、27个固件、57个Python、6个console、23个suite和3个配置检查通过；22个TLA+模型、控制台和真实S31 IDF构建通过。

Mac release打包及签名检查通过，已更新 `~/Xiaodai_Server/ESP Bot Server.app` 并启动，进程78276监听7443，配置哈希保持不变。可执行文件SHA-256为 `5dbb7f65cdf8964c837851c4a0abd0aab2d62fe2f86189eeee5c74ccb7bfc94a`；旧包备份在本次证据目录 `before-silent-input.app`。本次没有刷固件、没有额外播放声学测试音频；新增实板声学验收not_run。私有证据在 `~/Library/Caches/esp-bot/silent-input-20261205/`。不使用GitHub CI，不改配网/模型分区或用户音量；不把本次改动称为声学唤醒或打断问题已修复。

## 官方示例与上游源码核查

已取得并固定到源代码版本，保存在本次私有证据目录的 `upstream/sources.json`；这是源码对照，没有宣称把上游示例刷进S31运行。

- [Espressif 官方 VAD 示例](https://github.com/espressif/esp-skainet/blob/97885d425d951b41a50747e2c33743d0e233a3e3/examples/voice_activity_detection/main/main.c)：区分静音/语音状态，先补VAD缓存再保存语音帧。该采集示例没有“没听清”TTS流程；我们这句重试播报属于Mac产品层自行加入，并非ESP-SR必需步骤。示例的静音阈值不应直接当作本产品的性能目标。
- [Espressif 官方 AFE 唤醒示例](https://github.com/espressif/esp-skainet/blob/97885d425d951b41a50747e2c33743d0e233a3e3/examples/wake_word_detection/afe/main/main.c)及[语音通信示例](https://github.com/espressif/esp-skainet/blob/97885d425d951b41a50747e2c33743d0e233a3e3/examples/voice_communication/main/main.c)：用于对照feed/fetch、输入通道和处理模式。小呆当前已使用官方AFE和VAD cache；不能因已有这些调用就认定首字完整或AEC已验收。当前M输入、AEC关闭不具备已验证的播放中双讲基础。
- [XiaoZhi 主循环](https://github.com/78/xiaozhi-esp32/blob/64fce182127080bcb7854c13206dc37a60ccd217/main/application.cc)：自动模式通过播放排空事件延后开启收音，主循环不阻塞等待；AEC关闭使用AutoStop，有AEC才选Realtime。正常Speaking状态只有Realtime保持语音处理。
- [XiaoZhi 音频服务](https://github.com/78/xiaozhi-esp32/blob/64fce182127080bcb7854c13206dc37a60ccd217/main/audio/audio_service.cc)：判定播放排空时同时检查队列、解码在途和输出在途，停止重置使用播放generation排除旧数据。小呆已有硬件回执、token和有界队列，应对照其事件顺序验证实际行为，不能用模型完成或网络发送完毕代替声卡完成。

这次应用到修改中的边界是：空输入直接回到有界重听控制，不创建额外失败播放任务。持续对话、AEC与打断仍需用上述示例作同板受控对照，不能靠删提示音宣称解决。

第一次完整回归确实抓到9个后台任务交付测试失败：我把“能否产生失败提示”错误地同时作为普通待交付结果的准入条件。已把禁止范围收窄到四类收音失败，全部47个非ignored网关测试重跑通过；失败版本没有部署，原失败报告保留。随后最终完整回归也已通过，见上述报告。
