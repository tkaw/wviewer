"""Build the PDF used by the tests (Japanese CID font, 2 pages).

    python3 tests/fixtures/make_pdf.py tests/fixtures/sample.pdf

sample_lo.pdf is sample.docx converted to PDF with LibreOffice:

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
