# Luna 工具与声音覆盖补充：2026-12-05

上一轮的 20 轮模型检查和最终 App 的休眠实板复测不足以代表完整语音验收。本轮扩展回归范围，并把工具执行、回答语义、音频传输、硬件状态、声学与延迟分开判定。没有修改产品运行代码、模型提示或固件，也没有重新部署，沿用上一轮本机 App/S31；安装 App 可执行 SHA-256 复核为 `8594dde13053ab901d423112a57b267e8aa71e76448a0db3999908a518d9d891`。

## 可重复用例

- `./tools/sim-bot intents`：50 轮真实 Luna，台词与逐轮观察点在 `tests/regression/luna/dialogue.json`。涉及身份、检索及来源、问题与控制的区分、跨学科改口与回忆、两条提醒的精确取消、离线控制失败及恢复、儿童安全、冒充授权与引用注入。真实 Brain、执行器和隔离 SQLite，模拟设备没有物理连接。
- `tests/regression/voice/tool_dialogue_scenes.json`：16 轮实板“种子商店”对话，计算、改口、英语、语文、自然科学、搜索、来源追问、历史、地理、回忆、引用、儿童安全、播报中插话、恢复、停止。复用 `interrupt_probe.py`。Tingting 中文，165/175/185 语速，0.3/0.8/1.5 秒追问间隔；组首 USB 激活，不能算声学唤醒通过；只有失败时才显式恢复。
- 收紧 `interrupt_probe.assess`：模型完成或短 ACK 结束不能代替最终播放结束和其后的监听。增加三个测试（含初始激活必须同时收到服务监听与固件 capture.ready），保留“缺少最终播放/追问”“ACK结束但后续回答未完成”的反例。运行中的实板采集使用启动时版本，保存原始结果；结束后用加严后的正式判定函数重评同一份原始事件，另存结果，不覆盖原记录。

本轮没有改变产品状态迁移，因此复跑既有 TLA+，不新增测试编排的产品孪生。所有本地自动检查仍通过完整入口执行，不使用 GitHub CI。

## 真实 Luna

实录：`~/Library/Caches/esp-bot/intents/run.fOMb7gqN`。50/50 动作、回执、数据库与非空响应检查通过。所有无提醒动作的轮次核对提醒表快照不变；有动作的轮次核对真实回执及待处理条数，审阅还检查了具体提醒对象。

逐轮审阅 `coverage-20261205/model-review.json`：49 轮按各自语义观察点通过；天气一轮完成真实搜索，但具体温度/降雨概率没有独立动态页面证据，事实验收 not_run。审阅者是 Codex 对本次实答的逐条检查，不是多名真人评分或统计准确率。ESP-SR 回答独立对照了其引用的 [Espressif ESP32](https://docs.espressif.com/projects/esp-sr/en/latest/esp32/speech_command_recognition/README.html)、[ESP32-S3](https://docs.espressif.com/projects/esp-sr/en/latest/esp32s3/speech_command_recognition/README.html) 官方 MultiNet 文档；不把文档性能描述当作 S31 实测。

文字输入到完整结果中位数 2749 ms，最慢 47466 ms（官方 ESP-SR 检索），天气检索 24429 ms。这不是首 token、声音首音或人耳响应延迟，不能宣称响应体验合格。自然表达允许等价答案，例如英语纠错回答 `Can I borrow your pencil?` 与另一种 `from you` 表达都可以。

## 实板与本机完整回归

本轮证据根目录：`~/Library/Caches/esp-bot/coverage-20261205/`。19 个声学场景均已尝试：16 轮主测试中，前 13 轮连续对话在不重新唤醒的情况下完成；用加严后的正式 `assess` 对同一份原始事件重评，13/16 具备新响应、最终播放结束及其后的监听。不是 13 轮完整语音语义验收通过：USB 截图只能看到片段，所有自动记录的 `semantic_review` 仍为 not_run，另存 `screen-review.json` 记录实际看到的内容。计算/改口后的跨话题回忆、英语承接、拟人创作、历史先后、堪培拉、引用不休眠和劝阻爬椅子的可见片段均与问题相符。

| 场景 | 实际结果 |
| --- | --- |
| 前13轮普通问答/搜索/引用/安全 | 播放完成并恢复监听；搜索有实际 native started/completed；不等于完整ASR/听感验收 |
| tools-interrupt | 插话已送入；没有barge事件，出现plain_audio_disconnected和audio_too_quiet；该轮夹杂touch.wake，因果归因受污染，不能算纯语音成功 |
| tools-recovery | 明确Stop/USB wake恢复后仍出现audio_too_quiet、no_speech；没有完成新问题 |
| tools-stop | 停止语音已送入，没有确认取消播放；截图仍显示故事；失败 |
| 三个第二播放窗口追加场景 | 使用加严初始capture.ready门槛，但后续仍有audio_too_quiet；没抵达第二播放窗口，插话没有送入；前置条件失败，正式答案中打断not_run |

主测试原记录 `acoustic/report.json` 保留；加严终态判定在 `acoustic/reassessed.json`。追加场景保存在 `answer-overlap/report.json`。其中第一播放窗口可能是短ACK，不能把它自动当作正式答案；第二窗口尝试未成功建立有效重叠。失败没有被后续重试抵消。

13轮有首音回执的场景中，输入播放结束到首次音频started回执中位2285 ms、最慢8987 ms。首次音频可能是ACK，不是完整答案，也不是空气端听感。种子改口一轮有6268 ms发生在输入播放结束到Server turn.started之间，之后ASR约1281 ms；英语追问对应前段4544 ms。只据日志划分阶段，不把它直接归因为VAD或网络，也不都归咎于Luna。

测试结束显式Stop，关闭串口预览及自动播放；Mac输出音量恢复0.129999965，Bot音量没有修改，AEC/barge-in仍为关闭。采集开头观测到reset_reason=1启动，原因未另作归因，本轮没有执行烧录。完整本机回归 `./tools/check-functional-regression.sh` 已通过，报告 `~/Library/Caches/esp-bot/regression/20261205T134912Z-an7o5k2w/report.md`：91 个自动场景通过，32 个独立验收/暂缓项保持 not_run。Server 235、core 94、固件 27、Python 57、console 6、suite 23、配置 3 项通过；21 个 TLA+ 模型、控制台构建、真实 S31 IDF 构建通过。新采集器判定回归有17个定向测试，已在完整Python组重跑。没有 GitHub CI。

结论：测试覆盖已经扩大，且揭示了此前简单路径没有覆盖的失败；**实板语音整体验收未通过**。应优先沿保存的事件序列排查插话后的音频断流、低音量/空输入重试和恢复状态，再处理稳定的本地停止与完整起音。正式答案播放中的打断仍须在收音稳定后重新建立有效窗口测量，不能以本轮三个未到达窗口的尝试替代。生产家庭历史留存设置未改动，不从数据库恢复语音文本；屏幕预览只能验证可见片段，不能替代完整 ASR、语音内容和真人听感。

## 尚不能据此验收的范围

真人/儿童/口音、多距离与多人同时说话、跨天记忆/声纹权限、真实设备音量效果、提醒到点播报、断网重连、后台任务的真实外部服务、声学唤醒准确率仍需各自验收。相关既有本机故障注入和状态机测试会复跑，但不能替代这些实物/服务证据。AEC/barge-in 未启用；实板打断与停止照常执行并记录失败，不能因已知能力缺口跳过或算通过。
