# NefKon r38 ｜跨平台智能蒙版识别加速 · 2027-01-01
## 交付
- 构建源码：a74d4e1b8d5699339e9df147fbcf28b4ff752844b262c2d20bda01e9fab1302f，独立分支 codex/cross-platform-smart-speed-r38。合入既有 Android 1.4.0 的 39 个实际源码改动，同时保留主工作区已有修改，不推送。
- Windows 单一无SDK现代安装器：artifacts/windows/Unified-r38/NefKon-1.0.0-windows-x64-setup.exe，11,867,136B，SHA256 c565979cc581cc7b5f4559903401004b05868e80378e82eb3d22c5860613bd15。
- Windows 便携 ZIP：17,164,046B，SHA256 aa0b36863b231850e212668e548c2eb9fedd794fdd647f446cb58eb75dca4b92。对应源码归档：同目录 corresponding-source/NefKon-windows-corresponding-source-candidate.zip，2,318,095B，SHA256 d2679b99a7bf53ebcdfadf5e623839980d58d8dbb8fd5ece52c52efd8e4751edd；rawler LGPL分发仍需既有审核。
- Android：artifacts/android/local/NefKon-1.4.0-r38-debug.apk，100,279,913B（约95.6MiB），SHA256 d6a47d59ec988a23bc9b974482e8897dd0db23af74be94c61336f0e60cc6b3d9；1.4.0/code11，debug应用ID及签名与旧debug包相同，未验证真机覆盖安装；非正式生产签名。较旧APK增加约39.3MiB，主要为双ABI ONNX Runtime原生库。
- Mac：Apple Silicon all-targets交叉检查通过；Mac不在线，无本机 APP/PKG、CoreML/ANE实测。
## Windows性能证据
固定 DETR-R50 Panoptic 权重、预处理与算法。5张实际不同场景照片、各3轮CPU/CUDA，162个alpha数组与r37基线逐字节相同，IoU=1.0。
| 后端 | 冷会话p50/p95 | 暖会话p50/p95 |
|---|---|---|
| CPU | 3285/3730ms | 1723/2026ms |
| CUDA | 2339/3187ms | 223/298ms |
这是冷/暖会话对比，不是首次启动提速；UI端的RAW解码和首次加载仍需时间。
实际Windows GUI：CPU真实RAW首图3.9秒、后两张图2.2/2.0秒；CUDA首图4.1秒（含RAW准备和加载）、后两张图0.4/0.2秒。暖会话共用PID，重新选择最近已识别照片命中缓存无需推理。15秒空闲释放，18秒观察子进程已退出。
CPU禁用arena/memory pattern后任务peak1257MiB、闲置413/414MiB p50/p95；CUDA peak进程RSS1098MiB、闲置约1077MiB，整GPU观察峰2087MiB不能算该进程独占显存。CUDA profile 929 GPU节点+371 CPU节点。
Desktop session和模型指纹复用、最小开销的有界IPC、4张照片/36MiB候选缓存，源文件hash与身份/代际保护、取消和退出回收，窗口空闲不轮询。受控取消22–59ms无输出manifest；最终GUI真实暖会话推理在任务已进入后切图，旧PID退出、新照片重新启动，无旧蒙版写入。
## Android
实际加入可选离线ONNX Runtime 1.22.0 CPU推理，无Python依赖，模型懒加载、复用、18秒闲置释放、onStop/内存压力释放；取消/过期结果保护。共享真实人物、对象、风景类别，背景采用主体反选，不伪装成语义识别；可保存、叠加和独立调节。
模型单独选择：C:/Users/CyanCrane/AppData/Local/NefKonAI/smart-mask/detr-panoptic.onnx （172,282,717B，SHA256 f41a80cd659d1ae2e4981f2423955d983d28657d747e965ddc980b7768042de1）；拷贝到手机，局部 → 智能蒙版 → 选择模型 → 识别照片。下载地址 https://huggingface.co/Xenova/detr-resnet-50-panoptic/resolve/ea24b2d4e0bfae31f0a1299ba3fb892a2df064de/onnx/model.onnx 。原权重Apache-2.0，ONNX是HF Staff转换固定版本，ORT Android MIT，第三方声明已保留。模型不捆绑。离线重建官方AAR/POM路径 artifacts/android/local/ort-maven-cache；配置 NEFKON_ORT_MAVEN_REPO 到此根目录即可。
双ABI JNI实际编译、APK及diagnostic APK构建通过，8个实际包内ELF的16KiB对齐和APK zipalign均通过，JVM 57/57，Lint 0 errors。当前无实体ADB；隔离空白WHPX AVD两次启动但未注册ADB，未成功安装，不宣称ARM真机速度、NNAPI、耗电、仪器或UI测试通过。
## 跨端文件、回归
- 实际r37b人物原片hash、desktop真实TOML/.nkmask经Android JVM与Rust往返，全部MaskStack、alpha envelope及字节完全一致，Android生成的0/1/64/127/128/255 alpha也由Rust接受、异图拒绝。历史TOML v2及真实NEF host桥接测试另行通过。SAF直接写sidecar/ZIP交接均已实现包括版本/几何/alpha校验；因无可用设备，两条实际Android UI入口的完整往返仍待真机，不能以JVM结果等同。
- 最终Windows正式GUI智能人物/风景、线性相交、局部曝光、撤销重做、无模型重开、取消/切图防误写实际验证。3712×5568 RGB16 Display P3 TIFF同独立CLI比对0像素差异及ICC完全一致，源图不变。
- Windows工作区463 passed/0 failed/55 ignored默认；额外2个真实跨端ignored fixture运行通过，真实RAW host桥接通过；clippy -D warnings通过，macOS arm64 all-targets check通过。
- 真实统一Windows安装器 ALL_UNIFIED_SYSTEM_PASS：安装后完整RAW、两次升级保留SDK、重启、异常fingerprint拒绝、恢复runtime、卸载保留用户原厂SDK，原片/用户注册表未修改。无SDK和模型权重捆绑。
## 清理与证据
两次实测E盘释放：仅本轮独立AVD 6,270,382,080B (5.840GiB)，本轮编译/缓存/测试临时与样本副本 5,656,727,552B (5.268GiB)，合计11,927,109,632B (11.108GiB)。这是两个独立释放区间，不是整个开发周期的净空间变化。保留安装包、模型、SDK、源码、旧版本、正式样片和关键证据。
证据目录：target/Open-Denoise-Benchmark/SmartSpeed-20270101-r38（实际GUI、安装器、取消、包验证、跨端fixtures和alpha、JVM XML、lint、cleanup CSV）；性能对照 target/r38-smart-research/R38-PERSISTENT-RESEARCH.md。 
