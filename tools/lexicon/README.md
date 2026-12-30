# 小秋拼音输入法词库

[万象拼音 v18.4.3 标准版](https://github.com/amzxyz/rime-wanxiang/releases/tag/v18.4.3) 自带 [CC BY 4.0 许可的词库](https://github.com/amzxyz/rime-wanxiang-data/blob/wanxiang/LICENSE-SCOPE.md)。本项目只读取六张词表，独立转换并补充词条。分发派生词库时保留 [NOTICE.txt](../../assets/lexicon/NOTICE.txt) 中的署名、许可与改编说明。

## 重建

在项目根目录执行，依赖 Python 3.9 或更高版本的标准库。

```sh
python3 -I -B tools/lexicon/build.py
python3 -I -B tools/lexicon/check.py
```

首次构建下载 v18.4.3 的标准版 ZIP，校验 SHA-256 后存入 `.cache/lexicon/`。已有归档时可在第一条命令后附加 `--archive /path/to/rime-wanxiang-base.zip` 离线重建。构建脚本不会解压或运行上游程序。若变更发布版本，同时更新归档校验值和署名文件，再检查读音、词频范围及词条覆盖率。

## 数据约定

输出文件 `assets/lexicon/pinyin.tsv` 在本地生成，不随源码提交。它是无表头的 UTF-8 TSV，三列依次为以空格分隔的全拼音节、文字、正整数权重。行按拼音、文字排序。保留同词不同音，例如“行”的 xing 与 hang。去声调后拼音与文字都相同的重复项取最大权重。权重适合相对排序，不代表未经处理的语料出现次数。

- 每行保留 1 至 8 个汉字，音节与汉字逐一对齐。ü 写成 v，另收 lue 与 nue。嗯可输入 en 或 ng。
- 上游基础表中的三、四字词设 100 的权重下限。五字以上词条的常见权重为 10，单独保留。地名和多音字使用独立表。名人和艺人姓名的权重下限为 150。
- 个人选词应保存在用户目录。随应用分发的团队补充词可加在 [extra.tsv](extra.tsv)，重新生成 TSV 和程序使用的检索索引。

当前 TSV 包含 1,361,178 个互异的读音与文字组合、27,012 个不同汉字和 418 种音节拼写。检查工具验证逐行格式、顺序、重复项、单字覆盖率、常用词、多音字、ü 与分隔拼音。
