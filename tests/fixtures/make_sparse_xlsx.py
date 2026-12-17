# Sheet with empty rows and columns in between (top left is C3). Used by the tests in src/loader/table.rs
import sys, openpyxl
wb = openpyxl.Workbook()
ws = wb.active; ws.title = "まばら"
ws["C3"] = "見出し"; ws["E3"] = "右"
ws["D5"] = 42
ws["C6"] = "  "; ws["F6"] = "端"
ws["E9"] = "最後"
wb.save(sys.argv[1])
