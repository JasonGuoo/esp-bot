# KeywordWindow

模型只验证适配器的首帧顺序、静音窗口、许可撤销和睡眠状态隔离，不模拟 MultiNet 的声学识别率。实现入口为 `bot_audio_keyword_detect_afe`，真实 C 回归覆盖长静音、首帧缓存、重复缓存、非法缓存和撤销。

`DroppedOnset.cfg` 保留旧路径反例：Quiet → Start 只交付帧 3，丢失 AFE 留存的帧 1、2，违反 OnsetPreserved。复现：

```sh
java -cp "$HOME/workspace/temp/esp-bot/tlaplus/1.7.4/tla2tools.jar" tlc2.TLC -metadir /tmp/keyword-counterexample -config formal/tla/firmware/KeywordWindow/DroppedOnset.cfg formal/tla/firmware/KeywordWindow/KeywordWindow.tla
```

正常入口：`./tools/check-tla-twins.sh firmware/KeywordWindow`。此模型和本机假解码器不能替代实板完整词识别、双讲和自身回声验证。
