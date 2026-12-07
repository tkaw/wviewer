import sys, datetime, openpyxl
wb = openpyxl.Workbook()
ws = wb.active; ws.title = "売上"
ws.append(["日付", "品名", "数量", "単価"])
ws.append([datetime.date(2025, 1, 1), "りんご", 3, 120.5])
ws.append([datetime.datetime(2025, 1, 2, 9, 30), "みかん", 10, 80])
ws2 = wb.create_sheet("メモ"); ws2["A1"] = "備考"; ws2["A2"] = "テスト用"
wb.create_sheet("空")
wb.save(sys.argv[1])
