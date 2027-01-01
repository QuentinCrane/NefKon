# Android r55 · 整层蒙版覆盖与显影坐标一致性

版本 1.4.6 / versionCode 17，基于 Android r54 `d8f3902256ffcfceffcfabf93606a64a11afe7ff126dcb86303f02b96e18cae1`。不更改桌面通用配方或 `.nkmask` 存储格式。

## 使用

手机/平板：调整 → 局部 → 选定蒙版层 → 显示蒙版覆盖。红色透明覆盖跟随照片缩放和平移；切换层、反选、添加/减去/相交、裁剪旋转后更新真实覆盖；右下角可以关闭，临时失败可重试。调整局部强度时复用同一覆盖；禁用层、关闭全部调整、切换照片、进入比较或检焦会关闭覆盖。

## 实现

Android JNI 使用共享 core 的 `render_mask_preview_with_assets` / `adjust_rgb_mask_preview_with_assets` 从真实工作RGB16和已验证的 raster资产生成整层 alpha，应用同一显示几何与1280边长上限。JNI只传输线性灰度8位（尺寸头+alpha），独立透明Bitmap不混入主画面、直方图、吸管、保存和导出。主画面和alpha必须有同一来源SHA、引擎、几何、目标尺寸和正确任务代际。局部色调/强度对 alpha 无影响，严格同源覆盖复用，无需重复显影；全局或几何变化会更新。独立取消代际不会取消主画面生成，主画面新任务仍可使旧alpha取消；后台和低内存释放当前覆盖。core有意保留禁用层的 authored alpha以供编辑，Android此处只对启用的层显示，因此JNI和UI均明确拒绝禁用层。

## 验收

- 双ABI真实JNI编译、Gradle 80 JVM全通过（0失败、0跳过），Lint 0 errors / 43既有告警；独立instrumentation APK编译。另对同一生产Rust alpha协议/取消代码直接运行3项host tests全通过。
- 实际共享core（Windows已编译同共同核心）读取隔离Z30 DSC_4345.NEF及已有raster+Intersect配方。Independent、CameraMatched两引擎：原preview `464×696`，旋转90°并裁剪后 `523×314`；与主画面精确同尺寸。归零局部调整量仍产生完全相同alpha；反选线性16位互补误差≤1。Independent每个变换后像素与手工坐标参考逐像素一致；CameraMatched该样本alpha文件和Independent字节一致。alpha原始SHA `7F7CF3DC60997D0E48C522429CC5375770D27D8EE1494E5409C66A638630494D`、变换后SHA `63593963404DE3BB852147BC59AC43B9B62EC4EC2E741C1F75C089ECF51E129F`。
- 合成raster 96×64（Linear Add、Radial Subtract、Luminance Intersect）→49×65旋转裁剪，坐标、强度复用和反选均逐像素正确。源NEF SHA未改变：`C65860153229E959330661F38EADED3FF3D29ED8787A2835FD52A3EB9FBB3B9A`。
- APK 100,657,545 bytes，SHA-256 `10E86148FF75D6E89F33A1F101F27A8E2B2D73D5A30BE7E1378474AD8F524C35`；132成员，arm64-v8a/x86_64，8 ELF的16KiB load对齐、zipalign -P16、debug v2签名均通过；无模型权重/SDK/原片/密钥。
- ADB目前无连接设备。本轮未运行手机实际触控、后台/低内存回调或 JNI instrumentation。现已加入无模型设备probe，使用自动生成PNG（可选独立 `fixture.NEF`）检查成对alpha尺寸、逐坐标、局部强度、禁用/取消、前台渲染token不被覆盖取消、源字节不变：测试APK安装后用 `adb shell am instrument -w -e mode layer_overlay io.github.quentincrane.nefkon.debug.test/io.github.quentincrane.nefkon.SmartMaskBenchmarkInstrumentation`。正常产品APK不包含probe。
