# 智能蒙版

在显影界面打开「蒙版工具」，点击「识别对象」。识别结果按人物、主体、风景以及具体对象显示，选择需要的区域，再调节曝光、对比度、高光、阴影、色温或饱和度。每个蒙版仍可组合线性渐变、径向渐变、笔刷、擦除、色彩或亮度范围，使用添加、减去、相交或反选。主体反选只是主体选区的补集，不代表模型识别出的背景类别。

## 第一次使用

1. 在「蒙版工具」点击「获取识别模型」，下载下方固定版本 ONNX（172 MB）。
2. 点击「选择本地 ONNX 模型」选择下载的文件。也可将文件保存为 Windows `%LOCALAPPDATA%\NefKonAI\smart-mask\detr-panoptic.onnx` 或 macOS `~/Library/Application Support/NefKonAI/smart-mask/detr-panoptic.onnx`，应用会自动发现。
3. 复用独立 AI 去杂色的本地 Python 运行环境：NumPy、Pillow、onnxruntime（CPU）或对应的 ONNX Runtime GPU。运行设置使用现有 NefKonAI `runtime.toml`，或 `NEFKON_AI_PYTHON` 指定本地 Python。CUDA 需已正确安装匹配的 CUDA/ORT 运行时。默认 CPU，Windows 可选 CUDA；macOS CoreML 为实验路径。无需把模型或照片上传到识别服务。
4. 点击识别，选择实际候选。照片未识别出某个类别时不会显示可选的假蒙版。选择保存后的蒙版是本地编辑资产，重启、导出时不再依赖模型或 AI 运行环境。

## 数据交接

蒙版数据位于原片旁的 `NefKon Masks`，与 `NefKon Edits`、`NefKon Versions` 等一起保留。使用应用的保留编辑记录和版本的复制导入功能，可以移动同一张原片与其蒙版。跨不同照片同步局部调整时，先取消局部修饰选项，再对目标照片重新识别。

## 模型来源

- Meta DETR ResNet-50 Panoptic: https://huggingface.co/facebook/detr-resnet-50-panoptic （Apache-2.0；上游代码 https://github.com/facebookresearch/detr）。
- 固定转换版（Xenova/Hugging Face Staff）：https://huggingface.co/Xenova/detr-resnet-50-panoptic/resolve/ea24b2d4e0bfae31f0a1299ba3fb892a2df064de/onnx/model.onnx 。这不是 Meta 自行发布的 ONNX 文件。
- SHA-256 `f41a80cd659d1ae2e4981f2423955d983d28657d747e965ddc980b7768042de1`，172,282,717 bytes。
- COCO Panoptic 类别定义：https://github.com/cocodataset/panopticapi/blob/master/panoptic_coco_categories.json 。模型支持整个人及检测到的物件实例、天空、树、草、水体、山等具体分类，不提供独立皮肤、面部、发丝或任意点/框提示细分。

模型独立下载，不在安装包或仓库源码内；识别结果可能出现漏检、错分和边缘误差，可用普通蒙版工具修正。