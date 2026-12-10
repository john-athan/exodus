Fixtures for the importer.

- `mixed`, `epoch1904`, `hidden`, `longsst` (`.xlsx` and `.xls`): made for these tests. The
  `.xlsx` files come from a script that writes SpreadsheetML by hand (strings, numbers, dates in
  both epochs, booleans, formulas, several sheets, a shared string table of 150 KB); each `.xls`
  is the same workbook converted by `soffice --headless --convert-to xls`. Tests compare the
  two readers' results.
- `1904DateWindowing.xls`, `DateFormats.xls`, `StringFormulas.xls`, `TwoSheetsOneHidden.xls`,
  `testEXCEL_95.xls` (Excel 95, BIFF5), `password.xls` and `xor-encryption-abc.xls` (encrypted):
  written by Microsoft Excel, from Apache POI's test data,
  https://github.com/apache/poi/tree/trunk/test-data/spreadsheet, Apache License 2.0.
- The rest are small hand-made text files and `deflated.xlsx`.
