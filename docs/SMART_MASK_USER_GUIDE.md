# 智能蒙版

在显影界面打开「蒙版工具」，点击「识别对象」。识别结果按人物、主体、风景以及具体对象显示，选择需要的区域，再调节曝光、对比度、高光、阴影、色温或饱和度。每个蒙版仍可组合线性渐变、径向渐变、笔刷、擦除、色彩或亮度范围，使用添加、减去、相交或反选。主体反选只是主体选区的补集，不代表模型识别出的背景类别。

## 第一次使用

Apple Silicon 机型可[运行 Mac 安装脚本](macos/R38_TEST_SETUP.md)准备原版和加速模型、运行环境及 SDK。安装后进入「蒙版工具 → 识别照片对象」。

1. 在「蒙版工具」点击「获取识别模型」，下载下方固定版本 ONNX（172 MB）。
2. 点击「选择本地 ONNX 模型」选择下载的文件。也可将文件保存为 Windows `%LOCALAPPDATA%\NefKonAI\smart-mask\detr-panoptic.onnx` 或 macOS `~/Library/Application Support/NefKonAI/smart-mask/detr-panoptic.onnx`，应用会自动发现。
3. 复用独立 AI 去杂色的本地 Python 运行环境：NumPy、Pillow、onnxruntime（CPU）或对应的 ONNX Runtime GPU。运行设置使用现有 NefKonAI `runtime.toml`，或 `NEFKON_AI_PYTHON` 指定本地 Python。CUDA 需已正确安装匹配的 CUDA/ORT 运行时。默认 CPU，Windows 可选 CUDA；macOS 可选 Core ML 和 CPU 协同推理。无需把模型或照片上传到识别服务。
4. 点击识别，选择实际候选。照片未识别出某个类别时不会显示可选的假蒙版。选择保存后的蒙版是本地编辑资产，重启、导出时不再依赖模型或 AI 运行环境。

### 新电脑配置本地 AI（仅首次）

已能运行 AI 去杂色的电脑可以直接跳过。没有环境时，准备一个本地 Python 3.11/3.12 虚拟环境，先使用 CPU 版本即可：

```text
python -m venv .nefkon-ai
# Windows: .nefkon-ai\Scripts\python.exe -m pip install numpy pillow onnxruntime
# macOS:   .nefkon-ai/bin/python -m pip install numpy pillow onnxruntime
```

创建对应平台 `NefKonAI/runtime.toml`，其中 `python` 为该环境内 Python 可执行文件的绝对路径（示例中的路径需要替换）：

```toml
python = 'C:\AI\.nefkon-ai\Scripts\python.exe'
```

也可将 `NEFKON_AI_PYTHON` 指向本地解释器，仅在启动该应用的进程环境中设置即可。CUDA 使用对应的 `onnxruntime-gpu` 和匹配的本地 CUDA 组件，而不是同时安装两种 ORT；没有合适 CUDA 环境时直接选 CPU。配置、模型和原片都留在本机。

将模型放入上述默认目录即可在以后每次启动自动发现；本地文件选择器也支持临时试用任意位置的同一固定模型（SHA-256 校验）。
## 数据交接

蒙版数据位于原片旁的 `NefKon Masks`，与 `NefKon Edits`、`NefKon Versions` 等一起保留。使用应用的保留编辑记录和版本的复制导入功能，可以移动同一张原片与其蒙版。跨不同照片同步局部调整时，先取消局部修饰选项，再对目标照片重新识别。

## 模型来源

- Meta DETR ResNet-50 Panoptic: https://huggingface.co/facebook/detr-resnet-50-panoptic （Apache-2.0；上游代码 https://github.com/facebookresearch/detr）。
- 固定转换版（Xenova/Hugging Face Staff）：https://huggingface.co/Xenova/detr-resnet-50-panoptic/resolve/ea24b2d4e0bfae31f0a1299ba3fb892a2df064de/onnx/model.onnx 。这不是 Meta 自行发布的 ONNX 文件。
- SHA-256 `f41a80cd659d1ae2e4981f2423955d983d28657d747e965ddc980b7768042de1`，172,282,717 bytes。
- COCO Panoptic 类别定义：https://github.com/cocodataset/panopticapi/blob/master/panoptic_coco_categories.json 。模型支持整个人及检测到的物件实例、天空、树、草、水体、山等具体分类，不提供独立皮肤、面部、发丝或任意点/框提示细分。

模型独立下载，不在安装包或仓库源码内；识别结果可能出现漏检、错分和边缘误差，可用普通蒙版工具修正。

## Android 手机和平板

打开一张照片，进入「局部 → 智能蒙版」。首次点击「选择模型」，从下载目录选择上面的固定 FP32 DETR 文件；应用会校验 SHA-256 并复制到本机私有文件目录，之后不必再次选择。点击「识别照片」，选择实际识别的主体、人物实例或风景类别，确认后调整曝光等局部参数。手机和平板使用同一模型和配方/蒙版资产格式，已经保存的桌面蒙版不需要安装模型就可以继续显影。跨照片复制时取消包含照片专属智能蒙版的局部部分，在新照片重新识别。

移动端使用官方 ONNX Runtime Android 1.22.0 CPU 后端，模型独立下载（约164.3MiB）；应用不要求 Python，识别时不上传原片。需要较多内存的识别会话按需创建，18秒空闲、离开应用等情况释放。桌面会话15秒空闲释放，连续识别不同照片时复用已校验模型和会话，最近少量照片也可直接复用实际识别结果。CPU/CUDA 模型输出等价性已验证；具体手机速度仍需真机测量，不把桌面CUDA性能当作手机成绩。

Android APK含独立的ORT MIT和第三方声明。发布者可使用官方 Maven Central `com.microsoft.onnxruntime:onnxruntime-android:1.22.0` 构建；离线可通过 `NEFKON_ORT_MAVEN_REPO` 指向已核验的官方AAR/POM组成的临时 Maven 目录，无需更改系统配置。