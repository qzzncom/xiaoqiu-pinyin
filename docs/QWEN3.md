# 自行下载 Qwen3 重排模型

**这是可选功能。** 小秋安装包已包含日常打字、整句预测和快速纠错所需的模型。Qwen3 只在停顿后的深度复核中比较原文和替代词，不会接管每次按键，也不提供聊天功能。

这里使用 [MLX 社区发布的 Qwen3-Reranker-0.6B-4bit](https://huggingface.co/mlx-community/Qwen3-Reranker-0.6B-4bit)，源自 [Qwen3-Reranker-0.6B](https://huggingface.co/Qwen/Qwen3-Reranker-0.6B)。请选择这个 **MLX 4 位重排版本**。GGUF 和普通 Qwen3 聊天模型不能直接替代。权重和配套文件合计约 347 MB，Python 环境还需要额外空间。复核期间本机测得额外内存约 0.9 GB，任务结束后子进程退出。

## 1. 准备 Python 环境

需要 Apple 芯片 Mac 和原生 arm64 的 [Python 3.12](https://www.python.org/downloads/macos/)。将下面的命令依次粘贴到同一个「终端」窗口。安装 Python 包和下载模型时需要联网，这些步骤不读取输入记录。请只使用自己信任的环境和模型。

```bash
QWEN="$HOME/Library/Application Support/Xiaoqiu/Qwen3"
mkdir -p "$QWEN"
python3.12 -m venv "$QWEN/venv"
"$QWEN/venv/bin/python" -m pip install --upgrade pip
"$QWEN/venv/bin/python" -m pip install mlx mlx-lm tokenizers huggingface_hub
```

如果已准备好可用的专用环境和模型目录，可以跳到第 3 步。目录名和层级需要与下方一致，支持使用指向本机已有文件夹的符号链接。不要覆盖已有的环境或模型。

## 2. 下载指定版本

使用 Hugging Face 的 [hf 命令行工具](https://huggingface.co/docs/huggingface_hub/guides/cli) 下载小秋验证过的版本。可选的 `--dry-run` 参数能先列出文件及大小。

```bash
"$QWEN/venv/bin/hf" download mlx-community/Qwen3-Reranker-0.6B-4bit \
  --revision 5f324548f1d20c2b5a450f126fc6ef2fb1126524 \
  --local-dir "$QWEN/model"
```

也可以从[该版本的文件列表](https://huggingface.co/mlx-community/Qwen3-Reranker-0.6B-4bit/tree/5f324548f1d20c2b5a450f126fc6ef2fb1126524)手动下载，放进 `$QWEN/model`。保留完整文件名，确保没有多套一层模型文件夹。下载的是实际权重文件，不能用模型网页或 Git LFS 指针代替。

```text
~/Library/Application Support/Xiaoqiu/Qwen3/
├── venv/bin/python
└── model/
    ├── config.json
    ├── model.safetensors
    ├── model.safetensors.index.json
    ├── tokenizer.json
    └── tokenizer_config.json
```

## 3. 校验文件，离线试跑

在已安装小秋 0.3.3 或更高版本的 Mac 上运行。校验值对应上方固定版本。测试只使用下面写出的两句话。

```bash
QWEN="$HOME/Library/Application Support/Xiaoqiu/Qwen3"
(
  cd "$QWEN/model" || exit 1
  shasum -a 256 -c <<'SUMS'
1d212560a5b1c36186787fdae19f11f20fecfc29bef91522e12a8e0d118f4545  model.safetensors
be75606093db2094d7cd20f3c2f385c212750648bd6ea4fb2bf507a6a4c55506  tokenizer.json
09adff58b65e9305009c9caa4923b3365b18dd2f84135b44168aaf869278bea4  config.json
SUMS
)
```

三项都显示 `OK` 后，可断网执行下列命令。

```bash
SCRIPT="$HOME/Library/Input Methods/小秋拼音输入法.app/Contents/Resources/rerank.py"
printf '%s\n' '[["我想买点牛奶和面包。",["我明天要去长沙。","我明天要去超市。"]]]' | \
  "$QWEN/venv/bin/python" -I -B "$SCRIPT" "$QWEN/model"
```

看到包含两个数值的数组即可确认模型已加载并完成评分。实测输出为 `[[-8.15625, -6.625]]`，第二个数更大，表示「超市」与后文更吻合。不同版本的数值可能略有差异。若出现 `ModuleNotFoundError`，请检查是否在上面的虚拟环境中安装了依赖。若找不到权重，检查文件层级和校验值。小秋不会自动下载缺失的文件。

## 4. 启用和移除

1. 从小秋菜单打开「上下文纠错」，再勾选「启用 Qwen3-Reranker 重排」。也可以在「纠错模型设置…」中保存开关。只需 Qwen3 时可以让 Clef 2 保持关闭。
2. 下一次需要深度复核时，小秋通过本机管道把候选和上下文交给 Python 子进程。运行脚本设置离线模式，不向 Hugging Face 发送文字。文件缺失或模型不可用时，内置输入和快速纠错仍可用。
3. 暂停使用时取消勾选。若要释放磁盘空间，等评分结束后在访达中打开 `~/Library/Application Support/Xiaoqiu/`，仅移走自己为本步骤创建的 `Qwen3` 文件夹。保留同级的个人词库和选词记录。若复用了现有目录，请只移除链接。

可以在 [本地评分脚本](https://github.com/qzzncom/xiaoqiu-pinyin/blob/main/tools/review/rerank.py) 和 [Rust 调用端](https://github.com/qzzncom/xiaoqiu-pinyin/blob/main/src/review.rs) 检查处理流程。
