# 空の行・列をはさんだシート（左上が C3）。src/loader/table.rs のテストで使う
import sys, openpyxl
wb = openpyxl.Workbook()
ws = wb.active; ws.title = "まばら"
ws["C3"] = "見出し"; ws["E3"] = "右"
ws["D5"] = 42
ws["C6"] = "  "; ws["F6"] = "端"
ws["E9"] = "最後"
wb.save(sys.argv[1])
