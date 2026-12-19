#!/usr/bin/env python3
"""
Generate sample reconciliation spreadsheets (.csv & .xlsx) and sample invoice HTML/PNG
under demos/samples/ using only Python 3.8+ standard library (optional Pillow for PNG).
"""

import csv
import html
import os
import zipfile
from pathlib import Path

SAMPLES_DIR = Path(__file__).resolve().parent / "samples"

LEDGER_ROWS = [
    ["orderNo", "date", "customer", "amount", "remark"],
    ["ORD-202612-001", "2026-12-01", "华东科技有限公司", 1280.50, "软件订阅费"],
    ["ORD-202612-002", "2026-12-02", "星辰制造集团", 560.00, "云主机续费"],
    ["ORD-202612-003", "2026-12-03", "远航物流", 2400.00, "企业版年费（台账多记100）"],
    ["ORD-202612-004", "2026-12-04", "清风传媒", 880.00, "仅内部台账存在（待渠道补录）"],
    ["ORD-202612-005", "2026-12-05", "天马电商", 199.90, "短信包充值"],
]

CHANNEL_ROWS = [
    ["orderNo", "date", "channel", "amount", "remark"],
    ["ORD-202612-001", "2026-12-01", "微信支付", 1280.50, "正常入账"],
    ["ORD-202612-002", "2026-12-02", "支付宝", 560.00, "正常入账"],
    ["ORD-202612-003", "2026-12-03", "银联对公", 2300.00, "实际到账 2300.00"],
    ["ORD-202612-005", "2026-12-05", "支付宝", 199.90, "正常入账"],
    ["ORD-202612-006", "2026-12-06", "微信支付", 450.00, "仅渠道流水存在（漏记台账）"],
]


def _col_letter(idx: int) -> str:
    res = ""
    n = idx + 1
    while n > 0:
        n, rem = divmod(n - 1, 26)
        res = chr(65 + rem) + res
    return res


def write_minimal_xlsx(path: Path, sheet_name: str, rows):
    """Write a minimal valid .xlsx workbook using Python stdlib zipfile."""
    sheet_rows_xml = []
    for r_idx, row in enumerate(rows, start=1):
        cells_xml = []
        for c_idx, val in enumerate(row):
            ref = f"{_col_letter(c_idx)}{r_idx}"
            if isinstance(val, (int, float)) and not isinstance(val, bool):
                cells_xml.append(f'<c r="{ref}"><v>{val}</v></c>')
            else:
                escaped = html.escape(str(val))
                cells_xml.append(f'<c r="{ref}" t="inlineStr"><is><t>{escaped}</t></is></c>')
        sheet_rows_xml.append(f'<row r="{r_idx}">{"".join(cells_xml)}</row>')

    sheet_xml = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">'
        f'<sheetData>{"".join(sheet_rows_xml)}</sheetData>'
        "</worksheet>"
    )
    workbook_xml = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" '
        'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">'
        f'<sheets><sheet name="{html.escape(sheet_name)}" sheetId="1" r:id="rId1"/></sheets>'
        "</workbook>"
    )
    workbook_rels = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
        '<Relationship Id="rId1" '
        'Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" '
        'Target="worksheets/sheet1.xml"/>'
        "</Relationships>"
    )
    root_rels = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
        '<Relationship Id="rId1" '
        'Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" '
        'Target="xl/workbook.xml"/>'
        "</Relationships>"
    )
    content_types = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
        '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
        '<Default Extension="xml" ContentType="application/xml"/>'
        '<Override PartName="/xl/workbook.xml" '
        'ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>'
        '<Override PartName="/xl/worksheets/sheet1.xml" '
        'ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>'
        "</Types>"
    )

    with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_DEFLATED) as zf:
        zf.writestr("[Content_Types].xml", content_types)
        zf.writestr("_rels/.rels", root_rels)
        zf.writestr("xl/workbook.xml", workbook_xml)
        zf.writestr("xl/_rels/workbook.xml.rels", workbook_rels)
        zf.writestr("xl/worksheets/sheet1.xml", sheet_xml)


def write_csv(path: Path, rows):
    with open(path, "w", encoding="utf-8", newline="") as f:
        writer = csv.writer(f)
        writer.writerows(rows)


def try_write_sample_invoice_png(path: Path):
    """Generate a crisp Chinese invoice PNG if Pillow + a CJK font are available."""
    try:
        from PIL import Image, ImageDraw, ImageFont
    except ImportError:
        return False

    font_candidates = [
        "/System/Library/Fonts/Hiragino Sans GB.ttc",
        "/System/Library/Fonts/PingFang.ttc",
        "/System/Library/Fonts/STHeiti Medium.ttc",
        "/Library/Fonts/Arial Unicode.ttf",
        "C:\\Windows\\Fonts\\msyh.ttc",
        "C:\\Windows\\Fonts\\simhei.ttf",
    ]
    val_font_candidates = [
        "/System/Library/Fonts/Helvetica.ttc",
        "/System/Library/Fonts/Avenir.ttc",
        "C:\\Windows\\Fonts\\arial.ttf",
        "C:\\Windows\\Fonts\\consola.ttf",
    ]
    font_path = next((p for p in font_candidates if os.path.exists(p)), None)
    if not font_path:
        return False
    val_font_path = next((p for p in val_font_candidates if os.path.exists(p)), font_path)

    img = Image.new("RGB", (1200, 620), "#ffffff")
    draw = ImageDraw.Draw(img)
    title_font = ImageFont.truetype(font_path, 42)
    body_font = ImageFont.truetype(font_path, 34)
    val_font = ImageFont.truetype(val_font_path, 36)

    draw.rectangle([(24, 24), (1176, 596)], outline="#b91c1c", width=4)
    draw.text((400, 48), "增值税电子普通发票", fill="#b91c1c", font=title_font)
    draw.line([(48, 120), (1152, 120)], fill="#cbd5e1", width=2)

    rows = [
        ("发票代码：", "044001900111", val_font),
        ("发票号码：", "88997766", val_font),
        ("开票日期：", "2026-12-19", val_font),
        ("购买方名称：", "飞鱼台测试科技有限公司", body_font),
        ("价税合计（小写）：", "¥1280.50", val_font),
    ]
    y = 155
    for label, value, vf in rows:
        draw.text((70, y), label, fill="#1e293b", font=body_font)
        bbox = draw.textbbox((70, y), label, font=body_font)
        draw.text((bbox[2] + 8, y), value, fill="#0f172a", font=vf)
        y += 82

    img.save(path, "PNG")
    return True


def write_sample_invoice_html(path: Path):
    content = """<!DOCTYPE html>
<html lang="zh-CN">
<head>
  <meta charset="UTF-8" />
  <title>模拟电子发票预览（供截图识别测试）</title>
  <style>
    body { margin: 0; padding: 32px; background: #f8fafc; font-family: "Microsoft YaHei", "PingFang SC", sans-serif; }
    .invoice { width: 760px; margin: 0 auto; background: #fff; border: 2px solid #b91c1c; padding: 28px 36px; border-radius: 6px; }
    h1 { text-align: center; color: #b91c1c; margin: 0 0 18px; font-size: 24px; letter-spacing: 2px; }
    .row { display: flex; justify-content: space-between; font-size: 18px; padding: 10px 0; border-bottom: 1px dashed #e2e8f0; }
    .row:last-child { border-bottom: none; }
    .label { color: #475569; font-weight: 600; }
    .val { color: #0f172a; font-weight: 700; font-family: Consolas, Menlo, monospace; }
  </style>
</head>
<body>
  <div class="invoice">
    <h1>增值税电子普通发票</h1>
    <div class="row"><span class="label">发票代码：</span><span class="val">044001900111</span></div>
    <div class="row"><span class="label">发票号码：</span><span class="val">88997766</span></div>
    <div class="row"><span class="label">开票日期：</span><span class="val">2026-12-19</span></div>
    <div class="row"><span class="label">购买方名称：</span><span class="val">飞鱼台测试科技有限公司</span></div>
    <div class="row"><span class="label">项目名称：</span><span class="val">*信息技术服务*云主机租用费</span></div>
    <div class="row"><span class="label">价税合计（小写）：</span><span class="val">¥1280.50</span></div>
  </div>
</body>
</html>
"""
    path.write_text(content, encoding="utf-8")


def main():
    SAMPLES_DIR.mkdir(parents=True, exist_ok=True)
    write_csv(SAMPLES_DIR / "ledger.csv", LEDGER_ROWS)
    write_csv(SAMPLES_DIR / "channel.csv", CHANNEL_ROWS)
    write_minimal_xlsx(SAMPLES_DIR / "ledger.xlsx", "内部台账", LEDGER_ROWS)
    write_minimal_xlsx(SAMPLES_DIR / "channel.xlsx", "渠道流水", CHANNEL_ROWS)
    write_sample_invoice_html(SAMPLES_DIR / "sample-invoice.html")
    png_ok = try_write_sample_invoice_png(SAMPLES_DIR / "sample-invoice.png")
    if not png_ok:
        print("  (Pillow/CJK font not found; skipped sample-invoice.png, use sample-invoice.html)")
    print(f"Generated sample assets in {SAMPLES_DIR}:")
    for p in sorted(SAMPLES_DIR.iterdir()):
        print(f"  - {p.name} ({p.stat().st_size} bytes)")


if __name__ == "__main__":
    main()
