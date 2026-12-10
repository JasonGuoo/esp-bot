# 播放断流与恢复：2026-12-05

## 修复范围

本轮接着排查 `coverage-20261205/acoustic/tools-interrupt.json` 的 `plain_audio_disconnected`。旧实板日志证明发生过断流，但没有足够底层错误细节确定 socket 关闭的根因；插话也未触发 barge，而且随后有人工触摸，因此不能把本轮修复称为已解决该次声学故障。

源码确认另一个恢复缺口：网关只在收音或继续入队 PCM 时观察传输退出。等待设备 ready 时，或最后一帧已入队但尚未写完时，PCM worker 退出不会立即通知设备，需要等播放期限。`audio.cancelled` 后迟到的重复 ready 也会重新使旧播放可发送。

现在监听现有 Tokio sender 的 closed 通知，不增加线程或新传输；每个播放只报告一次，并拒绝失败流的 ready。原 token/stream/硬件租约保留至真实终结回执或显式取消；下一轮创建新通道，不能回退为未协商的 WSS PCM。

关键兼容边界：固件可在收到 E 后先关 TCP，再报 DAC 完成。新增仅占一个 stream id 的 written_finish，由真实 write_all 成功写出 E 才更新；它不是入队成功，也不代表扬声器完成。已经写完 E 的关闭继续等待实际硬件回执，不能误取消句尾。select 等待期间 E 可能完成，分支执行时再次检查。

## 实现前参考

- 本机锁定 Tokio **1.54.1** 的 [Sender::closed 官方示例及文档](https://docs.rs/tokio/1.54.1/tokio/sync/mpsc/struct.Sender.html#method.closed)，实际读取 Cargo registry 的 `sync/mpsc/bounded.rs` 源码和示例；closed 可在 select 中安全取消，接收端退出后保持可观测。也读取 `net/tcp/split_owned.rs`：丢弃 OwnedWriteHalf 关闭写方向。网页 master echo 示例获取失败，没有声称读过它；本机匹配版本示例可用。
- 复用已固定的 [XiaoZhi audio_service.cc](https://github.com/78/xiaozhi-esp32/blob/64fce182127080bcb7854c13206dc37a60ccd217/main/audio/audio_service.cc) 和 [application.cc](https://github.com/78/xiaozhi-esp32/blob/64fce182127080bcb7854c13206dc37a60ccd217/main/application.cc)，本轮重新读取其队列、在途输出、generation 和 playback_drained 后再开监听的源码。采用的是“传输完成与硬件排空分离、旧播放不能恢复”的边界，继续使用小呆既有 PCM/WSS 协议和硬件回执，不照搬 XiaoZhi 的 Opus 协议。
- Espressif AFE/VAD 及 S31 示例此前固定源码研究仍适用于当前硬件，但本次没有修改采集、阈值或 AEC，也没有把读过示例当成实板验收。

## 回归与边界

`gateway/playback_disconnect_tests.rs` 使用真实 TLS 网关、认证 TCP PCM、临时数据库和 ASR 故障替身/缓存音频，不调用云模型。兼容/解耦 × live/非 live 四种组合：播放前与发送中断开共 8 组（800 ms 通知界限），E 后先关 TCP 后报完成与先报完成后关 TCP 共 8 组正常顺序。覆盖一次取消、重复 ready 拒绝、未收到硬件终结前 session_busy、终结回执接纳、显式 Stop、新捕获密钥以及旧 ready 被拒绝。

`plain_audio` 的有界 duplex 测试调用正式 writer 和 try_output，在 8 字节容量下强制最后帧入队后仍写入阻塞，再断开读端；验证 worker 关闭通知且没有伪造 E 已写出。真实 TCP 正常传输、HMAC 篡改和 stream id 隔离继续运行。该故障注入不是 Wi-Fi 或扬声器测试。

`protocol/PlaybackDisconnect` 模型区分 Prepared、Queued、Written、断线通知、真实终结与 Stop；保留旧队列完成后停止观察的活性反例。TLC 的公平调度不证明毫秒响应，正常 E 后关闭不能被标成失败。

临时关闭本次新增的传输退出监听、保持最终测试不变后，播放前断开用例在 800 ms 内没有收到取消，实际回归失败；随后恢复源码。证据保留在私有目录 `~/Library/Caches/esp-bot/playback-disconnect-20261205/no-close-observer-counterexample.log`。最初将所有 E 后关闭当故障的测试已修正，保留开发日志但不将其作为缺陷证据。

最终完整回归 `./tools/check-functional-regression.sh` 已通过，报告 `~/Library/Caches/esp-bot/regression/20261205T142526Z-6hasfnz9/report.md`：93 个自动场景通过、32 个独立验收/暂缓项 not_run；240 个 Server、94 个 core、27 个固件、57 个 Python、6 个 console、23 个 suite 和 3 个配置检查通过；23 个 TLA+ 模型、控制台及真实 S31 IDF 构建通过。早先的 `20261205T142039Z-j3puogm0` 运行跨越开发调整，不作为最终版本验收，以上最终报告已重新完整运行。

Mac release 打包和签名检查通过，已更新 `/Users/jason/Xiaodai_Server/ESP Bot Server.app`；PID 93027 监听 7443，brain.json 配置哈希保持不变。可执行文件 SHA-256：`670a7004c5a5bdcaf63fd9526e282e169e5ba0b0edfd16762b2fe123a9f2858e`。私有证据目录 `~/Library/Caches/esp-bot/playback-disconnect-20261205/` 保留构建/安装日志和旧包 `before-playback-disconnect.app`。启动及监听只证明网关启动，不证明真实模型推理或设备声学已通过。没有更新固件或改变用户音量/配网/模型分区。

本轮尚未做新实板声学/真人验收；打断识别、睡眠唤醒和原实板断流根因仍未解决，不使用 GitHub CI。
