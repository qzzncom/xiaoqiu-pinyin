# 小秋打字基准

在仓库根目录运行。先用 `scripts/build.sh` 生成应用资源。以下命令用同一引擎依次测系统默认分配策略和关闭大块缓存的表现。

```sh
tools/perf/build.sh current
tools/perf/run.sh current baseline 1 55 full 1000 default
tools/perf/run.sh current tuned    1 55 full 1000 0
tools/perf/compare.py baseline tuned
```

构建脚本把当前源码复制到临时目录编译，独立程序保存在 `.cache/typing-perf/bin/`。比较两个版本时，改代码前后分别用不同的程序名构建。运行参数依次为程序名、新日志名、轮数、键距毫秒、语料集、末尾空闲毫秒和 `MallocLargeCache`。只传前两项时，其余默认为 `1 55 full 1000 app`。

- `app` 读取打包应用的 `Info.plist` 中的 `LSEnvironment.MallocLargeCache`。若没有此项则采用系统默认。传 `default` 可清除该变量，传 `0` 或 `1` 可指定值。末项省略时，已有同名环境变量优先。
- `full` 每轮 25 组、321 键，含全拼、简拼、混输和连续上文。`1 120 light 1000` 测轻负载，`3 20 full 1000` 测多轮热态。使用临时个人目录，不操作输入源，不调用 Qwen3 或 Clef。
- 结果在 `.cache/typing-perf/logs/<日志名>/`。保留逐键 JSONL、内存 CSV、摘要、源码及资源校验值。对比时核对语料、参数和资源，并写出前五候选、上文及提交差异 TSV。
- `sync_ms` 为单次按键调用耗时。`final_ms` 从最后一键算到该版本所有已派发请求合并完成，`tail_ms` 扣除该键同步耗时。队列名表示逻辑路由。候选超时上限 3 秒，超时单列。首选及前五命中仅反映这组用例。
- 独立采样器每约 5 毫秒读取引擎进程的物理内存占用。打字窗口从预热后第一键到最后一次提交。峰值另含初始化。500 MB 按 500000000 字节计算。基准不含系统输入法界面。
- 通过 `XIAOQIU_BENCH_INDEX=/path/to/lexicon.bin tools/perf/run.sh current large 2 35 full 1000 app` 可把已有的小秋附加索引复制到临时目录，测试启用个人词库或独立词库的影响。仅使用测试用词，不要分享含个人词条的日志。若要比较相同数据，核对日志目录里的 `index.sha256`。

- 用 `XIAOQIU_BENCH_HEAD=/path/to/demo.xqhead tools/perf/run.sh current writing 2 35 full 500 app` 比较启用个人写作模型后的排序、延迟和内存。程序在空的测试目录中建立临时选择，不修改实际启用状态。请只用公开材料训练的测试模型，日志包含候选文字和权重校验值。
