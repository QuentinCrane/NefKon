# 四步接入 Nikon SDK

macOS 源码版请按 [Mac 原厂显影接入指南](macos/R38_TEST_SETUP.md)构建本机适配器。以下步骤适用于 Windows。

Windows 安装包只有一个。安装好就能修图，原厂显影可按需接入一次。

## ① 获取本地 SDK

打开 [Nikon Image SDK 下载入口](https://sdk.nikonimaging.com/apply/selectcategory)，选择 **Operations for NEF/NRW files (RAW image)**（RAW 图像类别），按 [官方申请流程](https://sdk.nikonimaging.com/apply/guide) 完成本地 SDK 获取和安装/解压。

## ② 准备连接组件

NefKon 通过兼容适配器使用 SDK。已经拥有适配器时，准备下列任一形式：

- EXE：nefkon-local-render.exe（或同名带版本后缀），与它需要的 SDK 运行库放在同一目录。
- ZIP：压缩上面的 EXE 和它声明的运行库，文件直接位于 ZIP 根目录。示例：

    my-local-adapter.zip
    ├── nefkon-local-render-r25.exe
    ├── 运行库（适配器实际声明的 DLL）
    └── 其余必需资源

如果只有官方 SDK 包，先完成官方安装，并准备兼容适配器。[本地构建适配器的具体命令及接口说明](CONNECT_LOCAL_PROVIDER.md#3-准备自己的适配器已有授权源码) 适用于已经取得对应源码使用权的用户。

## ③ 连接

在 RAW 的调整栏点击「接入 SDK…」，或进入 **编辑 → 选项 → 处理与元数据**。打开「接入教程」，也可以直接点击「浏览适配器」，选择 ZIP / EXE、勾选授权，再点「验证并接入」。

![应用内四步教程](media/sdk-guide-steps.png)

## ④ 完成

显示 SDK 版本与校验结果即可。重新打开 NefKon，在 RAW 调整栏看到「本地外部显影」，以及可用原厂调整项。

![实际成功接入状态](media/sdk-guide-ready.png)

![实际原厂显影状态](media/sdk-guide-native.png)

## 以后使用

直接覆盖升级即可，不需要重复接入。ZIP 导入后，即使删除原 ZIP，也保留本机已导入组件；直接选择的 EXE 请保留原文件。以后更换 SDK 可重新选，暂时不用可点击「断开本地 SDK」。卸载 NefKon 不会删除独立保存的连接和导入组件。

如果只拿到原厂安装程序，请先安装 SDK，再选择兼容适配器；版本或文件有变化时重新验证即可。更多问题见 [完整接入说明](CONNECT_LOCAL_PROVIDER.md)。

本指南中的实际工作区截图已裁剪至设置及原厂工具区，不含示例照片、个人路径或运行库文件。
