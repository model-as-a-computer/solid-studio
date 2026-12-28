# Solid Studio · 五工艺试算示例

这些小模型用来检查导入、选件、试算和确认。压缩包内的七个 CAD 文件与走查记录使用同一批输入。它们没有生产签核。

## 打开示例

1. 解压到一个新目录。在 Solid Studio 新建空白项目，导入下表中的文件或文件夹。
2. 对 STL 确认毫米单位并核对尺寸。试算批量选 200。导入 URDF、STEP 和 3MF 时读取文件里的单位及装配位置。
3. 选中零件，打开顶部 **工艺报价**。切换试算数量，查看五行单价、整批合计与相对当前分配的差额。整批合计已经包含模费。点击 **复制报价表** 再粘贴到表格，按 Esc 返回。
4. 选中一个零件，进入 **3 Adapt → 工艺仿真 → 五工艺对比**。切换 FDM、注塑、CNC、SLA 和 SLS/MJF，查看每件成本、整批费用、模费和下一步。
5. 查看其他工艺后返回原分配。试算本身不会改写工艺、确认制造或下发打印任务。确认前单独检查项目约束、设备尺寸、材料、强度和工艺证据。

| 输入 | 用途 | 核对方法 |
|---|---|---|
| `coupling.stl` | 连接板 | 52 × 44 × 11 mm，通孔直径 16 mm。200 件时默认 FDM 约 ¥10.72/件，注塑约 ¥159.79/件，模费已摊入。可切换到 20、2,000 和 5,000 件观察变化。 |
| `sleeves.3mf` | 同名导套 | 两个实例在 X 方向相距 70 mm。分别选择 `item_1_obj_1` 与 `item_2_obj_1`。 |
| `slides.urdf` | 导轨与双滑块 | 有三个可见构件。滑块外形不同，两个相似名称对应独立 ID。 |
| `array.step` | 四个定位块 | 分别选择四个实体。相邻定位块的长宽方向不同。STEP 导入需要可用的 OCCT 转换工具。 |
| `spacers/` | 名称与尺寸 | 导入整个目录。`left_shoulder` 长 300 mm，`m02` 长 40 mm。它们是隔块，名称不会触发机械臂模板或历史模流。 |
| `visor.stl` | 故意缺一个三角面的开口件 | 尺寸 40 × 30 × 10 mm，独立实心方坯为 12 cm³。原零件体积和整机成本待估。修复前请勿用于生产。 |

## 单位检查

想复现尺寸超限时，可将同一个 `coupling.stl` 按厘米另行导入。最长边会变成 520 mm，当前 FDM、SLA 和粉床设备都会超限。再按毫米导入，最长边应恢复为 52 mm。请按自己的源设计选择正确单位。

## 命令行复核

在 Solid Studio 源码根目录下，把 `/path/to/Solid-Studio-Samples` 换成解压目录的绝对路径。使用已经配置好的 Relax JIT 环境。

~~~sh
samples=/path/to/Solid-Studio-Samples
python3 -B tools/solid-jit.py --offline --cli -- assembly compare \
  --path "$samples/coupling.stl" --stl-unit mm --batch 200 --json
python3 -B tools/solid-jit.py --offline --cli -- assembly compare \
  --path "$samples/sleeves.3mf" --part-id item_2_obj_1 --batch 200 --json
~~~
