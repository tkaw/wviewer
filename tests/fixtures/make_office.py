"""Build the Word / PowerPoint files used by the tests.

    python3 tests/fixtures/make_office.py tests/fixtures
"""
import sys
from pathlib import Path

import docx
import pptx
from pptx.util import Inches

out = Path(sys.argv[1])

# Small image embedded as a picture (a blue square with a white line)
from PIL import Image, ImageDraw

img = Image.new("RGB", (64, 32), (40, 90, 200))
ImageDraw.Draw(img).line((0, 16, 63, 16), fill=(255, 255, 255), width=3)
img.save(out / "sample.png")

d = docx.Document()
d.add_heading("報告書", level=0)
d.add_heading("概要", level=1)
d.add_paragraph("これは一段落目です。")
p = d.add_paragraph("太字")
p.add_run("と普通").bold = False
d.add_paragraph("")
d.add_paragraph("箇条書き一", style="List Bullet")
d.add_paragraph("箇条書き二", style="List Bullet 2")
d.add_heading("数字", level=2)
t = d.add_table(rows=2, cols=2)
t.cell(0, 0).text = "項目"
t.cell(0, 1).text = "値"
t.cell(1, 0).text = "売上"
t.cell(1, 1).text = "100"
d.add_picture(str(out / "sample.png"))
d.add_paragraph("最後の段落")
d.save(out / "sample.docx")

s = pptx.Presentation()
slide = s.slides.add_slide(s.slide_layouts[1])
slide.shapes.title.text = "はじめに"
body = slide.placeholders[1].text_frame
body.text = "一つ目の要点"
para = body.add_paragraph()
para.text = "詳細"
para.level = 1
slide.notes_slide.notes_text_frame.text = "話すこと"
slide.shapes.add_picture(str(out / "sample.png"), Inches(6), Inches(5))
slide2 = s.slides.add_slide(s.slide_layouts[5])
slide2.shapes.title.text = "表のスライド"
tbl = slide2.shapes.add_table(2, 2, Inches(1), Inches(2), Inches(4), Inches(1)).table
tbl.cell(0, 0).text = "A"
tbl.cell(0, 1).text = "B"
tbl.cell(1, 0).text = "1"
tbl.cell(1, 1).text = "2"
s.save(out / "sample.pptx")
