"""テスト用の PDF（日本語の CID フォント、2ページ）を作る。

    python3 tests/fixtures/make_pdf.py tests/fixtures/sample.pdf

sample_lo.pdf は sample.docx を LibreOffice で PDF にしたもの:

    soffice --headless --convert-to pdf tests/fixtures/sample.docx
"""
import sys
from reportlab.pdfgen import canvas
from reportlab.pdfbase import pdfmetrics
from reportlab.pdfbase.cidfonts import UnicodeCIDFont
pdfmetrics.registerFont(UnicodeCIDFont("HeiseiMin-W3"))
c = canvas.Canvas(sys.argv[1])
c.setFont("HeiseiMin-W3", 14); c.drawString(72, 750, "一ページ目の日本語テキスト")
c.setFont("Helvetica", 12); c.drawString(72, 720, "Hello PDF")
c.showPage()
c.setFont("HeiseiMin-W3", 14); c.drawString(72, 750, "二ページ目")
c.save()
