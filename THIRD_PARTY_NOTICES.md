# 第三方资源与许可

小秋拼音输入法自研代码采用 [GNU GPL 第 3 版](LICENSE)（GPL-3.0-only）。小秋的 Rust 拼音解码、候选合并、上下文纠错逻辑和 macOS 界面由本项目实现。下列外部资源各自保留其版权和许可。上游项目未为小秋提供背书。

## 随应用提供

| 组件 | 用途与改动 | 来源和许可 |
| --- | --- | --- |
| Nova GPT-2 v1 | 内置中文候选预测、整句评分、快速纠错。将发布权重转换为 Core ML 模型和字表，未再训练 | © Nova contributors · [原始权重和版本](https://github.com/nova-ime/nova-model/releases/tag/v1) · [模型来源](https://github.com/qzzncom/xiaoqiu-pinyin/blob/main/assets/model/NOTICE.txt) · [GPL-3.0](https://github.com/nova-ime/nova-model/blob/main/LICENSE) |
| 万象拼音 v18.4.3 词典 | 选取六张表，统一无声调拼写、去重、调整权重、补充词条后生成检索索引 | amzxyz（AMZ）及万象拼音贡献者 · [标准版](https://github.com/amzxyz/rime-wanxiang/releases/tag/v18.4.3) · [改编说明](https://github.com/qzzncom/xiaoqiu-pinyin/blob/main/assets/lexicon/NOTICE.txt) · [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| Rust 标准库 | 编译链接的运行时库 | [标准库版权声明](licenses/COPYRIGHT-library.html)及[许可文本](licenses/licenses/) |
| Rust crates | 见下表 | [各依赖版权及许可全文](licenses/crates/) |

可从输入法菜单打开「关于小秋拼音输入法…」离线查看模型来源、GPL 全文和词库署名。源码包中的 `scripts/model.sh` 固定上游 [Nova 转换工具](https://github.com/nova-ime/nova-macos/blob/1fd649233ccd855f848877092db58dd09ff3b230/nova-lm/tools/gguf_to_coreml.py) 和模型校验值，`tools/lexicon/build.py` 固定词库来源和校验值。相应发布版本的源代码和构建脚本见 [GitHub Releases](https://github.com/qzzncom/xiaoqiu-pinyin/releases)。

## Rust 依赖

直接依赖为 `memmap2` 和 `serde_json`。下表含 Cargo.lock 锁定的间接依赖及编译期依赖。双许可证依赖随本发行版提供 MIT 文本，unicode-ident 另附 Unicode 许可。

| 包及版本 | 采用的许可 |
| --- | --- |
| [itoa 1.0.19](https://crates.io/crates/itoa/1.0.19) | [MIT](licenses/crates/itoa-1.0.19-MIT.txt) |
| [libc 0.2.192](https://crates.io/crates/libc/0.2.192) | [MIT](licenses/crates/libc-0.2.192-MIT.txt) |
| [memchr 2.8.4](https://crates.io/crates/memchr/2.8.4) | [MIT](licenses/crates/memchr-2.8.4-MIT.txt) |
| [memmap2 0.9.12](https://crates.io/crates/memmap2/0.9.12) | [MIT](licenses/crates/memmap2-0.9.12-MIT.txt) |
| [proc-macro2 1.0.113](https://crates.io/crates/proc-macro2/1.0.113) | [MIT](licenses/crates/proc-macro2-1.0.113-MIT.txt) |
| [quote 1.0.47](https://crates.io/crates/quote/1.0.47) | [MIT](licenses/crates/quote-1.0.47-MIT.txt) |
| [serde 1.0.230](https://crates.io/crates/serde/1.0.230) | [MIT](licenses/crates/serde-1.0.230-MIT.txt) |
| [serde_core 1.0.230](https://crates.io/crates/serde_core/1.0.230) | [MIT](licenses/crates/serde_core-1.0.230-MIT.txt) |
| [serde_derive 1.0.230](https://crates.io/crates/serde_derive/1.0.230) | [MIT](licenses/crates/serde_derive-1.0.230-MIT.txt) |
| [serde_json 1.0.157](https://crates.io/crates/serde_json/1.0.157) | [MIT](licenses/crates/serde_json-1.0.157-MIT.txt) |
| [syn 3.0.12](https://crates.io/crates/syn/3.0.12) | [MIT](licenses/crates/syn-3.0.12-MIT.txt) |
| [unicode-ident 1.0.27](https://crates.io/crates/unicode-ident/1.0.27) | [MIT](licenses/crates/unicode-ident-1.0.27-MIT.txt) 和 [Unicode-3.0](licenses/crates/unicode-ident-1.0.27-Unicode.txt) |
| [zmij 1.0.23](https://crates.io/crates/zmij/1.0.23) | [MIT](licenses/crates/zmij-1.0.23-MIT.txt) |

## 构建环境和可选组件

Apple 的 InputMethodKit、AppKit、Core ML、Accelerate、Foundation 和 Carbon 由 macOS 提供。模型转换需要 Python、PyTorch、coremltools 和 NumPy，不随应用分发这些环境。

可选的 [Qwen3-Reranker-0.6B MLX 4 位模型](https://huggingface.co/mlx-community/Qwen3-Reranker-0.6B-4bit)及其 Python 环境需用户自行准备。Clef 2 需要用户已有的兼容本地服务。两者默认关闭，安装包不包含它们的权重。搜狗和 Rime 仅说明兼容的导入格式，安装包不含用户导入的词库。
