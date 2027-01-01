# Android r54 · 智能蒙版复用与资源生命周期

版本：1.4.5 / versionCode 16，基于共同源码 `0c0aef699ff1e93196e83a1c1982a4332347a8a1583bd8407c57ba578002956d`。本轮只修改 Android 产品源码、测试和记录；配方 v2、`.nkmask`、显影参数、模型及识别阈值不变。

## 改动

- 精确结果复用：真实原片 SHA-256、模型 SHA-256、工作 RGB 三通道摘要、源/模型输入尺寸和预处理策略共同作为键。缓存只在前台进程内，最多两个条目/6 MiB alpha；同一输入再次识别可跳过 ORT 会话初始化和推理。输入来源、模型完整性仍核验。识别空结果也可复用，超预算结果不缓存。
- Bitmap 租约：关闭弹窗、切图、取消时转移/释放所有权，工作线程仍读取的位图不会提前回收；未展示的 overlay 回收，展示帧随 Compose 生命周期退出。关闭、低内存、后台或模型切换不会触及已保存的蒙版/配方。
- 取消代际：立即失效缓存，并在可用时通知活动 ORT RunOptions 终止；旧任务不得覆盖新选择。后台清空缓存与模型会话；模型空闲 18 秒释放仍保留。
- DETR 100 个 query 的 winner 使用有符号字节，-1 表示未命中、0–99 为有效索引。输出 alpha、分类、置信度、实例/queries 与阈值均与原实现一致。工作尺寸 768×512 少 1,179,648 字节 winner 分配。

## 验收

- Gradle 离线真实构建：78 JVM 测试，0 失败/0 错误/0 跳过（含真实桌面配方与 mask 互操作、缓存 LRU/失效/资源并发、索引 99 与哨兵、独立后处理参考 SHA、取消）；Lint 0 errors / 43 warnings；debug APK 与独立 instrumentation APK 构建成功。
- arm64-v8a / x86_64 实际 Rust/JNI 构建；8 个 ELF 的 PT_LOAD 对齐至少 16 KiB，zipalign -P 16 与 APK v2 debug 签名通过。132 entries；未打包模型权重、SDK、照片、密钥；100,575,625 bytes。APK SHA-256 `E6B312D569003494B6477324F9DA0F460C2E4330BF44FD5B9F8E67DC4FE05668`。
- 实际 Z30 DSC_4345.NEF 隔离副本：桌面原有配方→Android Kotlin 解码/重序列化→Rust 桌面实际显影，512×768 RGB16 P3 TIFF 全文件 SHA-256 一致 `DE5F2AA92E1569039D5F2FFFDE74B69383304BEBF65F7198065ABE1283BE13CD`，0 个变化像素，ICC 一致；Android 自行生成的灰度 alpha/配方也成功显影。源片 SHA 保持 `C65860153229E959330661F38EADED3FF3D29ED8787A2835FD52A3EB9FBB3B9A`。
- Host JVM（同一 Windows 机器，主线程 allocation counter，5 热身/9 交替轮次）合成四种输入：1/3/12/24 queries；每轮候选全部 metadata 与 alpha SHA 完全相同；分配少 1,179,648–1,179,680 B。p50 old→new: 4.143→4.990、7.567→7.975、21.048→20.390、421.196→420.426 ms。保留低分配改善；稀疏情形略慢、密集接近，不能宣称手机端推理提速百分比。
- ADB 无连接设备；没有启动用户模拟器。独立 instrumentation 入口会分开 cold、warm session、result-cache populate、second/hit，且验证 metadata/alpha SHA；等待实体 Android 验证耗时、峰值 RSS、取消及触控体验。

## 复现（Windows，已有 Android SDK/Gradle）

```powershell
$env:NEFKON_ORT_MAVEN_REPO = 'path/to/verified/ort-maven-cache'
cd apps/android
.\gradlew.bat --offline --no-daemon --max-workers=2 :app:testDebugUnitTest :app:lintDebug :app:assembleDebug :app:assembleDebugAndroidTest
```

已有真实交换样本时设置 `NEFKON_INTEROP_FIXTURE_DIR`、`NEFKON_SMART_INTEROP_DIR`、`NEFKON_SMART_INTEROP_ORIGINAL` 与 `NEFKON_MANUAL_INTEROP_DIR` 到隔离测试目录。设备连接后使用已有独立 smart-mask instrumentation 和经确认的模型/测试图片即可测量冷启动、热会话与缓存命中，不需要安装模型到正式图库。
