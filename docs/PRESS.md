# NefKon 产品简介与宣传素材

[项目首页](../README.md) · [英文介绍](../README.en.md) · [三端使用说明](README.md)

![NefKon 品牌横幅](media/cover.png)

## 产品简介

NefKon 是面向尼康 NEF 和 NRW 照片的本地 RAW 选片与无损修图工具。用手机或平板打开存储卡，放大检查焦点，给入选照片打星。回到电脑，在四图对比中选出最清晰的一帧，调整曝光、曲线和色彩，按文件夹批量导出。调整记录独立保存，随时可以从原片重新开始。

NefKon is a local RAW photo editor and culling tool for Nikon NEF and NRW files. Review and rate frames on an Android phone or tablet. On Windows and macOS, compare up to four shots, refine exposure and color, then export the set. Adjustments stay separate from your originals.

## 图片与标志

| 下载 | 画面 |
| --- | --- |
| [品牌横幅](media/cover.png) · [矢量字标](../assets/press/wordmark.svg) | 中英文首页和 Windows 安装向导共用 2160 × 738 横幅 |
| [桌面单图](media/workspace.png) · [四图对比](media/compare.png) | macOS 工作区的直方图、胶片栏和同一张图的四种调色效果 |
| [手机检焦](media/phone.png) · [平板调色](media/android.png) | Android 1.0.2 竖屏 200% 检焦与横屏曝光调整 |
| [矢量原稿](../assets/icons/nefkon.svg) · [应用图标](../assets/icons/nefkon.png) · [透明小标志](../assets/icons/nefkon-menu.png) | 石墨底上的钛灰、银白和黄色三片。菜单栏与移动端导航栏使用透明底简化版 |
| [Windows ICO](../packaging/windows/nefkon.ico) · [macOS ICNS](../packaging/macos/NefKon.icns) | Windows 含 9 种尺寸，macOS 含 10 份标准及双倍分辨率图像 |
| [Android 前景](../apps/android/app/src/main/res/drawable-nodpi/launcher_foreground.png) · [主题图标](../apps/android/app/src/main/res/drawable-nodpi/monochrome.png) | 启动器提供外轮廓，单色版用透明间隙分隔三片 |

横幅只使用矢量图形。桌面截图由 macOS 应用打开[演示图](../assets/demo/alpine.png)的四份副本后通过 `--capture-ui` 输出，窗口为 2880 × 1380，界面缩放为 110%。Android 截图来自 API 36 模拟器。相机文件的解码结果见[机型记录](CAMERAS.md)。

## 更新素材

维护者在仓库根目录运行 `node scripts/common/make-icons.mjs`。脚本需要 Node.js 和 librsvg，一次导出 Windows ICO、桌面和 Android 应用内标志、Android 启动器图层及横幅。在 macOS 上还会调用 iconutil 更新 ICNS。日常编译直接使用仓库内的成品。

标志几何形状来自 `assets/icons/nefkon.svg`，字标轮廓来自 `assets/press/wordmark.svg`。横幅与 Android 图层由 `scripts/common/render-brand.cjs` 排版。Windows 维护者如果只需从现有图标更新 Android 和横幅，也可使用以下命令。

```powershell
$tools = Join-Path $env:TEMP 'NefKonArtwork'
npm install --prefix $tools --no-save --ignore-scripts @resvg/resvg-js@2.6.2
$env:NODE_PATH = Join-Path $tools 'node_modules'
node scripts/common/render-brand.cjs
```
