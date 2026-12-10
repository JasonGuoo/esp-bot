# 连续对话修复与实板失败记录：2026-12-04

## 用户场景与本次修正

待机时完整叫「小呆小呆」或有意触摸，开始一次有限会话。回答后直接追问，无须再次叫名；屏幕保留上一条答案不应阻止收音。明确停止、道别或超时结束授权。

此前未提交改动把 `automatic_followup` 默认关闭，错误地把待机唤醒要求套用到每一轮。现在 `bot_runtime_default_config()` 和生产 `app_main` 都启用连续追问；模拟器跟随默认，仅显式环境变量能切换诊断模式。原有自动空输入重听、token 隔离及完成回执顺序继续保留。没有开启 AEC 或声学打断，没有修改设备音量、模型密钥或 Wi-Fi。

补充实际 C runtime 的十二轮回归：只激活一次，交替硬件播放完成与呈现完成的到达顺序，检查同一 session、新 turn token、旧答案保留、起音前无上行，以及超时后的陈旧起音不能重新开启会话。TurnPlayback TLA+ 增加连续模式完成后仍在 Followup 的不变量，连同 ListeningGate 与实现回归运行。场景映射为 BOT-09；BOT-07 只测试显式关闭连续模式的诊断配置。

## 构建与实际部署

- 本机 ESP-IDF 构建并通过 `/dev/cu.usbserial-210` application-only 刷写、校验。
- 板上 ELF SHA-256：`b766480490d8fbfdbd6a0cc4e0e0999316c1cf8e29dac9b612309a69e07d903d`。
- App 镜像 SHA-256：`1e8e1d8e633d1dcdbdb137293586815980c328f8c0c277dae0723a963d89f5f6`。
- Mac 保持已安装的源码版本 `24d1fe550495`，可执行文件 SHA-256 `2b82a033ad7f91564ea1640de22d3f54f231531fbc46755ff09f786de278bfb6`。
- 设备音量保持 38/60、未静音。测试 Mac 扬声器临时为 48%，结束恢复 13%；官方 USB 预览和单台 WSS 认证连接已恢复。

## 本机回归

完整入口 `./tools/check-functional-regression.sh`，不使用 CI。报告保存在本机：

`~/Library/Caches/esp-bot/board-20261204/responsiveness/regression-followup-delivery/`

最终完整运行：81 个场景 passed、31 个 not_run；17 个 C 程序、227 个服务端测试、91 个 core 测试、33 个 Python 测试、6 个控制台测试、17 个 TLA+ 模型及控制台/ESP-IDF 构建通过。not_run 包含真人、实板及真实模型的独立验收要求，不能由本机通过抵消。构建后的二进制哈希与已刷入镜像一致。

## 实板声学复测：未通过整组验收

入口为 `tests/regression/voice/board_probe.py`，十二题覆盖自然科学、数学、英语、历史、改写、上下文回忆与道别，使用 Tingting、Eddy、Flo，改变语速和停顿。输入通过 Mac 扬声器进入真实板子麦克风，由已安装 Bot Server 执行真实 ASR、模型和 TTS。

证据根目录：`~/Library/Caches/esp-bot/board-20261204/responsiveness/`。

| 运行目录 | 观察结果 | 判定 |
| --- | --- | --- |
| `live-continuous-01` | 第一次合成完整关键词未唤醒 | failed；不能声称关键词通过 |
| `live-continuous-manual-01` | 单次 USB 有意激活后，六道问题均得到理解、播放完成、最终完成和重新监听回执；没有重复叫名。夹有两次 `no_speech`。第七题理解后 `hardware_playback_failed`，会话退出 | failed；原始结果不覆盖，补充 `assessment-review.json` 明确恢复后的失败仍算失败 |
| `live-continuous-manual-02` | 单次 USB 激活后连续四题回执完整。界面确认“又来了一个小朋友”接住前文十二块饼干，回答四人各三块。第五题出现两次 `no_speech`、一次 `audio_too_quiet`，未得到理解与完成回执；终止后续试题 | failed；本次与本机回归存在重叠负载，不视为独立空载延迟基线 |

第一组英语题曾识别为“我才想要一点水”，回答语义随之改变；有回执不能当作 ASR 或回答质量通过。两组都没有完整完成十二轮，道别和后续未执行步骤仍为 not_run。USB 初次激活只隔离连续对话，不代表声学唤醒成功。服务端的播放结束到 listening 回执间隔也不等于物理麦克风恢复延迟。

测试器现已把题间空语音、音频失败、取消和未确认回执计入整组失败，首次失败停止；道别必须观察 `device.session_closed`，不能用每轮结束时短暂出现的 idle 冒充。旧事件和半行日志不能满足下一轮测试。上述判定都有可重复 Python 回归。

## 尚待解决

1. 空语音或过轻音频仍可能占用下一次提问；需对齐原始能量、VAD、麦克风/链路就绪和捕获 token，不能通过无限重试掩盖。
2. 第七题的 ready 与 failed 在服务端同一毫秒被处理，设备初始音频等待期限为两秒；符合准备回执处理延迟导致初包超时的现象，但延迟根因尚未定位，不能断言硬件故障，也未通过放大超时声称修复。
3. 真人完整关键词识别、多人自然声线、播放中打断仍未通过。实验性关键词缓存/AEC 修改已撤下，未混入交付镜像。

因此本次只确认纠正了“每轮必须重新唤醒”的默认策略并在实板观察到连续追问，不能称整套声音对话已可靠。
