# RP1 制造文件回归

从 URDF 单独拆分装配、核对随动成员并在输出后检索 STEP，见 [URDF 几何与装配恢复](URDF_RECOVERY.md)。

用上肢 6 个单实体 STEP、两份加工 BOM、两份 CMF 表和含手 URDF 做离线回归。原始文件由使用者在本地提供，仓库只保存路径、版本、摘要和回归观测值。原始料号、用量、材料和工艺大类取自制造资料。几何量来自指定版本文件的 OCCT 测量，连杆候选来自程序观测，均没有厂商的装配或价格背书。

## 复测

1. 取 [RP1_hardware 的固定版本](https://github.com/Roboparty/RP1_hardware/tree/69d03044283d72c5684c0963823eee5213069b10/01_Mechanic/02_Manufacturing)。将 `RP1_FILES` 设为仓库根目录，或指向保留原文件名的平铺目录。`benchmark.json` 的 `files` 列出所需的 10 个文件和 SHA-256。Excel 要用未另存的原件。
2. 将 `RP1_URDF` 设为 [rp1_description 固定版本](https://github.com/Roboparty/rp1_description/tree/15c13593c7066e93e405a57ad7c41b43f14078c6) 下 `urdf/rp1_30dof_hand.urdf` 的绝对路径，保留引用的相对网格文件。程序核对 URDF 文件和整套可视网格的摘要。
3. 在 Studio 仓库根目录用已有 JIT、OCCT 和 DRAW 依赖运行。输出目录须独立于正在编辑的工程。

```sh
mkdir -p "$PWD/target/rp1-bench"
python3 -B tools/solid-jit.py --offline --cli \
  --workspace "$PWD/target/rp1-bench" -- rp1-check \
  --fixtures "$RP1_FILES" --urdf "$RP1_URDF" \
  > "$PWD/target/rp1-bench/report.json"
```

JIT 内嵌面板若已设置 `SOLID_OCCT_CLI` 指向临时包装器，且同目录已有 `solid-occt-cli-real` 与 `occt-runtime`，可沿用当前会话的依赖。

```sh
mkdir -p "$PWD/target/rp1-bench"
env CARGO_HOME="$HOME/.cargo" SOLID_OCCT_CLI="$SOLID_OCCT_CLI-real" \
  python3 -B tools/solid-jit.py --offline --cli \
  --occt-libs "$(dirname "$SOLID_OCCT_CLI")/occt-runtime" \
  --workspace "$PWD/target/rp1-bench" -- rp1-check \
  --fixtures "$RP1_FILES" --urdf "$RP1_URDF" \
  > "$PWD/target/rp1-bench/report.json"
```

输入摘要或配置错误会中止运行。单件检查失败时，程序继续其他样本，打印 JSON 后以非零状态退出。检查 `failures`、`dimensions_for_review` 和对应的 `measurements`。报告中的价格均为人民币单件估算。工作区 `out/rp1-check` 保留表格校验数据、网格和切片预览，程序不发送打印任务。

程序还会生成 `out/rp1-check/RP1_7DOF_Review.xlsx` 并用 Studio 的表格解析器回读，核对 136 个料号的名称、材料和数量。请另存一份用于填写，下一次运行会更新生成文件。表内「备注」保存几何候选，只有经核对的 ID 才应填入 `URDF Link` 列。一行只能指定一个装配 ID，同一连杆可以出现在多行。这个表适合核对，不能据此推断完整的多实例装配关系。

## 核对方法

- **导入与实体** 每件按 0.35 mm 和 0.10 mm 两档离散化。检查单一有效实体、原件与独立 STEP 的 SHA-256、料号匹配、内核体积与三轴尺寸、网格闭合和边界边。体积和尺寸基准保留四位小数，读数复现限差为 0.0002 cm³ 和 0.0002 mm。对有效 B-Rep 的衍生网格，接缝修正上界为 0.005 mm，禁止体素重建和自动封孔。原始 STEP 保持不变。
- **形状复核** 用绝对体积相对误差 ≤2.5%、三轴跨度差最大值 ≤ 2 × 离散化参数 + 0.001 mm 作软件筛查。超限时保留记录并尝试正投影复核。另用 DRAW 对 6 份源文件执行工程图源检查，含精确拓扑、自交与内核容差。以 `drawing_source_ok` 单独报告。以上各限值只用于软件检查，不定义制造公差，也不改变 URDF 精密修复的 0.05 mm 参数。
- **BOM** 按 CNC、打印的顺序逐行核对料号、品名、材料、5DOF 和 7DOF 用量。将 140 行按制表符分隔、UTF-8 无 BOM、每行 LF 结尾的摘要与 `bom_rows_sha256` 比较。空白表示未知，零表示该配置不使用。两种配置的 CNC 和打印件总数分别为 127、44 和 141、52。CMF 只检查可读性及 75、20 行记录数。
- **连杆** 以 7DOF 运控头配置的 136 个料号做对照，未确认其与含手 URDF 的整机版本完全一致。先查名称和完整料号，再列出中文部位候选。将 6 个 STEP 的细网格与候选连杆的独立网格作双向配准。在 24 种轴向旋转中比较，允许统一比例变化不超过 1%，只报告采样 P95 ≤0.5 mm 且最大采样距离 ≤1 mm 的候选。当前样本的候选范围见 `registration_scope`。合并网格、左右件、任意旋转及简化几何都可能影响结果。`review_baseline` 只用来捕捉回归变化，禁止据此自动关联。
- **工艺与报价** 批量 200，先记录几何推荐，再用材料复核塑料工艺与金属牌号冲突。仅统计默认网格的 CNC 和 3D 打印两类，打印资料未细分到 FDM。原始命中数须至少 3，复核后须为 6。价格只校验默认工艺与复核工艺存在有限正价，且默认单件价与单件汇总相符。没有实际供应商报价，不能推断价格误差或准确率。
- **切片** 对 3 个打印样本运行引擎预览并验证层数、移动数、耗材和两个输出文件的摘要。参数为层高 0.2 mm、喷嘴 0.4 mm、20% 陀螺填充。此项不验证实物成形。

## 桌面核验

在独立 JIT 工程打开制造 STEP，向视口拖入对应的 XLSX。点配置按钮循环选择原始表、5DOF 和 7DOF。完整料号优先展示，金属件遇到塑料工艺时提示复核。打开 URDF 后拖入表格可看部位候选。单件 STEP 名称含可识别部位时，可查看几何候选。给自建的 XLSX 加 `URDF Link` 或「连杆编号」列即可明确指定装配中已有的零件 ID，区分大小写。候选不会自动定位、改价或替换模型。

更新样本时先复核上游版本、单位及配置差异，逐项解释新增或消失的候选。请勿用测试输出直接覆盖参考值。

## 已知差异

当前基准在 YCL.M000641 的 0.10 mm 网格上观察到约 0.276 mm 的三轴跨度最大差，超过 0.201 mm 筛查值，预期返回非零状态。诊断用的正投影跨度只供排查，不改变筛查结果。工程图源检查按严格条件单独统计，不能由网格闭合推断通过。生成的核对表与报价数据不会更改当前工程或作为出厂放行依据。
