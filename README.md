<p align="center">
  <img src="docs/media/icon.png" width="104" alt="小秋拼音输入法图标">
</p>

<h1 align="center">小秋拼音输入法</h1>

<p align="center"><strong>在 Mac 上打中文，整句预测和上下文纠错都在本机完成。</strong></p>
<p align="center">仅支持 Apple 芯片 Mac · macOS 15 及以上 · Rust · GPL-3.0</p>
<p align="center">
  <a href="https://github.com/qzzncom/xiaoqiu-pinyin/releases/latest"><strong>下载 Mac 版</strong></a> ·
  <a href="docs/PERSONALIZE.md">个人模型训练</a> ·
  <a href="docs/GUIDE.md">使用指南</a> ·
  <a href="docs/PRIVACY.md">本地数据与隐私</a> ·
  <a href="docs/QWEN3.md">选装 Qwen3</a> ·
  <a href="https://qzzn.com/tools/ime">开发者网站</a>
</p>

## 用自己的文章训练小秋

**v0.4.0 新增个人写作模型。** 选几篇自己写的定稿，让小秋根据上文学习你常用哪个同音字。训练和输入都在 Mac 本机完成，不上传文稿，也无需另装大模型。

1. 在输入法菜单打开「个人写作模型…」，点「一键训练…」，选择 TXT、Markdown 或 DOCX 文件。读取 DOCX 需要本机 Python 3。
2. 小秋会留出部分内容做验证。看首选有多少处变好、多少处变差，再用自己的上文和拼音对比两组候选。
3. **默认关闭。** 点「启用所选」后，从下一串拼音生效。可保留多份模型，随时切换、关闭或删除。个人词库和智能选词学习各自独立。

<img src="docs/writing-model.png" width="684" alt="小秋设置实测。上文为用单引号分隔，输入 yin 后，音从第二位升到第一位。">

上图的试字内容来自小秋的[公开使用指南](https://github.com/qzzncom/xiaoqiu-pinyin/blob/v0.3.4/docs/GUIDE.md#开始输入)。在设置里填入「用单引号分隔」和 `yin`，首选由「引」变为原文中的「音」。这次用其他四份项目文档训练，在留出的指南上，同音字首选有 56 处由错变对，22 处由对变错。个人模型也可能让部分简拼变差，建议先试再启用。

[查看训练步骤、公开材料和完整实测](docs/PERSONALIZE.md)

## 简拼与上下文纠错

**输入 `wjtbxqsx`，就能打出「我今天不想去上学」。** 小秋支持全拼、简拼和混输。遇到同音词，可以接着写下一句，让输入法根据后文再判断一次。

![小秋跨句纠错演示，输入“我想买点牛奶和面包”后，“长沙”自动改成“超市”](docs/media/review.gif)

上面这段演示里，`wmtyqcs` 先上屏为「我明天要去长沙」。接着输入「我想买点牛奶和面包」，小秋把前一句的「长沙」改成「超市」。如果后文是「高铁票已经买好了」，就保留「长沙」。自动修改后可以按 **Esc** 撤销，也可以关闭上下文纠错。

## 为什么用小秋

- **断网也能用。** 词典和中文模型随安装包提供。无需注册或登录，默认输入、整句预测、选词学习、词库导入和纠错全部在 Mac 本机完成。小秋不上传键入内容，不内置广告或行为分析 SDK。
- **快速出候选。** 每次按键先由 Rust 引擎查词。模型在后台计算，继续打字就丢弃过期结果。开始选词后，候选顺序锁定。
- **少打几个字母。** 全拼、简拼可以混用。打到有歧义的地方，只补全关键音节。八对模糊音独立开关，支持平翘舌和前后鼻音组合。
- **以词定字。** 选中「桦树」，删掉「树」，下次输入 `hua` 时「桦」就能排得更靠前。智能选词学习默认开启，可随时停用、[查看或清除记录](docs/GUIDE.md#智能选词学习)。
- **一屏最多 25 个候选。** 按 ↓ 展开，再按 `5` 高亮第五行，按 `3` 选第三个，或用空格确认该行第一个。
- **带上自己的词库。** 支持搜狗细胞词库 `.scel`、搜狗 SGPU v3 明文个人词库 `.bin`、Rime 单表和常见文本格式。导入前可预览、去重和合并，个人词库可导出为 TSV。[迁移方法与限制](docs/GUIDE.md#迁移个人词库)

| 想输入 | 可以这样打 | 用到的功能 |
| --- | --- | --- |
| 我今天不想去上学 | `wjtbxqsx` | 每个字一个首字母 |
| 我今天不想去上学 | `wjtbxiangqushangxue` | 简拼与全拼混输 |
| 我想去上海吃饭 | `woxiangqusanhaicifan` | 打开 `s/sh`、`an/ang` 和 `c/ch` |
| 西安 | `xi'an` | 用单引号指定音节边界 |

简拼有多种解读，候选会受上文、词库和个人选词影响。跨句纠错需要当前应用支持读取和替换对应文字。

## 安装到 Mac

**仅提供 Apple 芯片的 arm64 版本。** 需要 macOS 15 或更高版本，不支持 Intel Mac、Windows、Linux 或 iOS。

1. 在 [GitHub Releases](https://github.com/qzzncom/xiaoqiu-pinyin/releases/latest) 下载 `.dmg` 和同名 `.dmg.sha256`。在下载目录运行 `shasum -a 256 -c Xiaoqiu-Pinyin-0.4.0-arm64.dmg.sha256`，请将命令中的版本号改为实际下载的版本。
2. 切换到其他输入法，打开磁盘映像，双击 **安装小秋拼音.command**。安装到当前用户目录，无需管理员权限，也无需安装 Rust 或 Python。
3. 从菜单栏选择「小秋拼音输入法」。如果列表尚未刷新，请退出登录后重新登录。打开「文本编辑」，输入 `nihao` 后按空格。

当前版本使用本地临时签名，**未经 Apple 公证**。macOS 可能阻止打开。请先确认下载来源和校验结果，再参考 [Apple 的说明](https://support.apple.com/zh-cn/guide/mac-help/mh40616/mac)，也可以[从源码构建](docs/BUILD.md)。更新前先切到其他输入法。卸载时运行映像内的「卸载小秋拼音.command」，默认保留个人词库。

## 速度实测

在 Apple M5 Ultra、macOS 27.2.1 上，用 v0.4.0 引擎和默认词典复测。每次预热后以 35 毫秒键距输入 25 组通用语料，重复两轮，共 642 键。两次测试均关闭 Qwen3 和 Clef。

| 测量项目 | [默认设置](docs/measurements/typing-0.4.0.txt) | [启用公开文档训练的模型](docs/measurements/typing-writing-0.4.0.txt) |
| --- | ---: | ---: |
| 按键同步处理耗时，中位数 / 95 分位 | 0.189 / 0.772 ms | 0.179 / 0.833 ms |
| 末键到候选稳定，中位数 / 95 分位 | 6.8 / 12.9 ms | 7.2 / 13.6 ms |
| 打字阶段物理内存峰值 | 328.4 MiB | 323.0 MiB |
| 含冷启动的峰值 | 566.0 MiB | 538.2 MiB |
| 首选命中 / 前五命中 | 50 次 / 50 次 | 46 次 / 48 次 |

启用后，两组简拼在两轮中都未命中首选。结果只反映这组用例，不代表日常输入准确率。耗时和内存只统计引擎，不含界面绘制或训练进程。不同硬件、负载和语料会影响结果。[复测方法](docs/BUILD.md#测量与打包) · [安装版内存测试](docs/measurements/lexicon/README.md)

## 技术与依赖

| 组件 | 在小秋中负责什么 |
| --- | --- |
| Rust、[memmap2](https://crates.io/crates/memmap2)、[serde_json](https://crates.io/crates/serde_json) | CPU 切分拼音，按需映射词库和辅助模型数据，搜索候选，处理选词记录及跨语言消息。这是核心代码的两个直接 Cargo 依赖。 |
| Swift、InputMethodKit、AppKit、Carbon | 接入 macOS 输入源、处理预编辑文字、绘制候选窗口，提供设置和词库管理。 |
| Objective-C++、Core ML、Accelerate | 连接 Rust 与 Apple 的推理和向量计算框架。CPU 与神经网络引擎（ANE）配合逐字预测，CPU 与 GPU 配合给整句打分和复核。实际硬件分配由 Core ML 决定。 |
| [Nova GPT-2 v1](https://github.com/nova-ime/nova-model/releases/tag/v1) | 内置本地语言模型，转换为 Core ML 格式。小秋独立实现拼音解码、候选合并和上下文纠错，保留上游模型署名。 |
| [万象拼音词库](assets/lexicon/NOTICE.txt) | 从六张基础表筛选、去重并补充词条，构建约 136 万组读音和词条的索引。 |
| Python、MLX、MLX-LM、Tokenizers | 用户选装 Qwen3 后，按需启动本地重排进程。默认输入不依赖这些组件。 |

### 可选的本地复核

[Qwen3-Reranker 自行下载指南](docs/QWEN3.md) 包含模型版本、命令、文件校验和离线自测。已有兼容服务的用户还可以启用 [Clef 2](docs/GUIDE.md#clef-2-复核)。二者默认关闭，安装包不带这两套权重。启用后，当前输入片段会交给本机进程或 `127.0.0.1` 服务处理。请只使用信任的组件。

个人词库和学习记录以明文保存在本机。首次下载、从源码构建和主动打开外部链接会访问网络。[查看数据范围、保存位置和清理方法](docs/PRIVACY.md)

## 开发与许可

[构建与测试](docs/BUILD.md) · [Rust 源码](src/) · [macOS 客户端](macos/) · [报告问题](https://github.com/qzzncom/xiaoqiu-pinyin/issues)

自研代码采用 [GNU GPL v3.0](LICENSE)（GPL-3.0-only）。Nova 模型 © Nova contributors，按 GPL-3.0 提供。万象词库及其改编采用 CC BY 4.0。完整来源、改动和第三方许可见[第三方声明](THIRD_PARTY_NOTICES.md)。
