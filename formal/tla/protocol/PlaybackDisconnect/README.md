# 播放断流及时通知与回执归属

Mac 网关必须在准备播放、发送中及最后一帧入队后都观察 PCM worker 退出；每个播放只发一次取消，不能被重复 ready 重启。TCP 退出不等于扬声器完成，租约仍由当前硬件终结回执或显式取消释放。下一轮使用新 transport/token；旧 ready 不能复活旧播放。

运行 `./tools/check-tla-twins.sh protocol/PlaybackDisconnect`。正常模型含两个 turn、最后帧入队和任意时点断流；公平调度 Detect 时，断流最终被通知或被终结/取消。`LostAfterQueue.cfg` 保留旧逻辑在最后帧之后不再检查断流的活性反例。TLC 不测毫秒延迟；真实 TLS/TCP 用例在兼容/解耦和 live/非 live 四种配置下、播放前/发送中断开共 8 组，限定 800 ms 收到取消，检查重复 ready、真实终结回执、Stop、新捕获和旧令牌。

结束标记 E 写出后，先关 TCP 后报硬件完成和先报完成后关 TCP 两种正常顺序各测 4 组，不能误发取消。另用 8 字节有界双工 I/O 调用真实 write_output/try_output，在最后帧已入队但写入阻塞时断开，验证未发布 E 写出及 worker 关闭通知。正常 TCP 读写及篡改回归也运行。模型不声称覆盖实际声学打断、唤醒、Wi-Fi 性能或断流原因；实板需要另验。
