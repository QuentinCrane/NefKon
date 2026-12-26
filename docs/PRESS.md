# NefKon 产品简介与宣传素材

[项目首页](../README.md) · [英文介绍](../README.en.md) · [三端使用说明](README.md)

![NefKon RAW 调色前后对比](media/cover.png)

## 产品简介

NefKon 是面向尼康 NEF 和 NRW 照片的本地 RAW 选片与无损修图工具。用手机或平板打开存储卡，放大检查焦点，给入选照片打星。回到电脑，在四图对比中选出最清晰的一帧，调整曝光、曲线和色彩，按文件夹批量导出。调整记录独立保存，随时可以从原片重新开始。

NefKon is a local RAW photo editor and culling tool for Nikon NEF and NRW files. Review and rate frames on an Android phone or tablet. On Windows and macOS, compare up to four shots, refine exposure and color, then export the set. Adjustments stay separate from your originals.

## 图片与标志

| 下载 | 画面 |
| --- | --- |
| [宣传图](media/cover.png) | 同一场景的调色前后对比。用于中英文首页和 Windows 安装向导 |
| [桌面单图](media/workspace.png) · [四图对比](media/compare.png) | Windows Studio 工作区，显示直方图、胶片栏和四种处理效果 |
| [手机检焦](media/phone.png) · [平板调色](media/android.png) | Android 1.0.2 竖屏 200% 检焦与横屏曝光调整 |
| [矢量标志](../assets/icons/nefkon.svg) · [透明 PNG](../assets/icons/nefkon.png) | 银白底、黑色光圈、白色 N 和橙色定位点 |
| [Windows ICO](../packaging/windows/nefkon.ico) · [macOS ICNS](../packaging/macos/NefKon.icns) | 各尺寸的应用图标 |

首页主图由 ImageGen 以[项目演示图](../assets/demo/alpine.png)为参考设计，再叠加原版矢量标志。图中的滑动分界和曲线是宣传插画。功能截图来自 Windows 应用和 API 36 Android 模拟器，画布内使用演示 JPEG。真实相机文件的解码结果见[机型记录](CAMERAS.md)。

## 更新素材

维护者先修改 `assets/icons/nefkon.svg`。运行 `node scripts/common/make-icons.mjs` 生成 Windows ICO、应用标志和小尺寸菜单标志，此步骤需要 librsvg。macOS 上还会通过 iconutil 生成 ICNS。

[宣传图源稿](../assets/press/grading.png)与标志分开保存。在仓库根目录执行以下命令可重新合成封面、同步 Android 应用内标志并导出启动器前景和单色图层。日常编译使用仓库内的成品。

```powershell
$tools = Join-Path $env:TEMP 'NefKonArtwork'
npm install --prefix $tools --no-save --ignore-scripts @resvg/resvg-js@2.6.2
$env:NODE_PATH = Join-Path $tools 'node_modules'
node scripts/common/render-brand.cjs
```
