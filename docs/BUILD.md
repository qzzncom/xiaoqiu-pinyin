# 在 Apple 芯片 Mac 上构建小秋

[返回首页](../README.md) · [预编译版](https://github.com/qzzncom/xiaoqiu-pinyin/releases/latest) · [本地数据与隐私](PRIVACY.md)

## 构建前

- 需要 macOS 15 或更高版本、Apple 芯片和原生 arm64 终端。安装完整 Xcode、Rust 稳定版和 Cargo。先确认 `xcrun --find coremlcompiler` 与 `cargo --version` 可用。
- 转换模型使用独立 Python 环境。实测使用 Python 3.12、PyTorch、coremltools 和 NumPy。安装完成后，日常打字不需要 Python。
- 首次构建联网下载 Cargo 依赖、万象词库、Nova 模型及固定版本的转换工具。仓库不包含模型二进制、转换缓存、个人词库或本机工具链。资源校验失败时请先检查下载文件，勿跳过校验。

```bash
git clone https://github.com/qzzncom/xiaoqiu-pinyin.git
cd xiaoqiu-pinyin
python3.12 -m venv .venv
.venv/bin/python -m pip install torch coremltools numpy
scripts/model.sh
scripts/build.sh
scripts/test.sh
```

已有合适的解释器时，可用 `XIAOQIU_PYTHON=/path/to/python scripts/model.sh`。已有完整的 `assets/model/` 时可跳过转换。[模型来源与校验](../assets/model/NOTICE.txt) · [基础词典的重建方法](../tools/lexicon/README.md)

`scripts/build.sh` 生成临时签名的 `dist/小秋拼音输入法.app`、`dist/小秋拼音设置.app`、`dist/小秋写作训练.app` 和 `dist/xiaoqiu-source`。`scripts/test.sh` 使用临时用户目录和真实的 Core ML 模型，不依赖 Qwen3 权重或外部 Clef 服务。若已完成[可选重排模型配置](QWEN3.md)，可在运行测试时额外指定 `XIAOQIU_TEST_QWEN="$HOME/Library/Application Support/Xiaoqiu/Qwen3" scripts/test.sh`。

## 安装与检查

先切换到其他输入源以免中断正在输入的内容，再运行下面的命令。安装脚本会将现有小秋应用备份到系统临时目录并输出位置，临时目录不适合长期保存。

```bash
scripts/install.sh
dist/xiaoqiu-source status
dist/xiaoqiu-source select
.cache/IMKSmoke nihao 你好
.cache/IMKSmoke wjtbxqsx 我今天不想去上学
```

临时测试窗口只向自身输入上下文发送按键。若菜单栏还没列出小秋，请退出登录后重新登录。应用标识为 `local.leisheng.inputmethod.Xiaoqiu`，简体中文输入模式为 `local.leisheng.inputmethod.Xiaoqiu.Hans`。

## 测量与打包

在已构建的仓库根目录运行。每次测试请选择新的日志名。

```bash
tools/perf/build.sh v040
tools/perf/run.sh v040 default040 2 35 full 500 app
scripts/release.sh
```

[基准工具说明](../tools/perf/README.md) · [v0.4.0 默认设置](measurements/typing-0.4.0.txt) · [启用个人模型](measurements/typing-writing-0.4.0.txt)。基准复制源码并在隔离目录编译，用同一套 Rust 处理逻辑统计同步响应和后台评分耗时。它不统计屏幕绘制时间。

要测个人模型，请先在同一终端按[公开文档复现实测](PERSONALIZE.md#从源码复现)生成权重，再运行 `XIAOQIU_BENCH_HEAD="$demo/docs.xqhead" tools/perf/run.sh v040 publicdocs040 2 35 full 500 app`。

打包脚本验证应用版本、架构、签名和署名文件，生成 `dist/` 中的只读 DMG 和同名 SHA-256 文件。脚本不执行安装，也不进行 Developer ID 签名或 Apple 公证。再次发布前请核实 [第三方声明](../THIRD_PARTY_NOTICES.md) 与所用 Rust 版本和 Cargo.lock 一致。
