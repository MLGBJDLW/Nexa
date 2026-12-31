import type { WorkbookPreviewCell, WorkbookStructuredPreview } from '../../lib/api';

// Index one offset per page, not an object for every cell in the file.
// A record may span lines. Keep formula-looking strings inert and preserve
// leading zeros, significant spaces and escaped quotes.
const maxRows = 500, maxColumns = 60;
export function delimitedTable(source: string, name: string) {
  const first = source.charCodeAt(0) === 0xfeff ? 1 : 0;
  if (first === source.length) return null;
  const delimiter = /\.tsv$/i.test(name) ? '\t' : ',';
  const pages: number[] = [];
  let rowCount = 0, columnCount = 0;
  function record(at: number, visit?: (column: number, value: string) => void, from = 0) {
    let column = 0;
    for (;;) {
      const start = at;
      const quote = source[at] === '"';
      if (quote) {
        at++;
        for (;;) {
          const close = source.indexOf('"', at);
          if (close < 0) return -1;
          at = close + 1;
          if (source[at] !== '"') break;
          at++;
        }
        if (at < source.length && source[at] !== delimiter && source[at] !== '\n' && source[at] !== '\r') return -1;
      } else {
        while (at < source.length && source[at] !== delimiter && source[at] !== '\n' && source[at] !== '\r') at++;
      }
      if (visit && column >= from && column < from + maxColumns) {
        const value = quote ? source.slice(start + 1, at - 1).replace(/""/g, '"') : source.slice(start, at);
        if (value) visit(column - from, value);
      }
      column++;
      if (source[at] !== delimiter) break;
      at++;
    }
    columnCount = Math.max(columnCount, column);
    if (source[at] === '\r') at++;
    if (source[at] === '\n') at++;
    return at;
  }
  for (let offset = first; offset < source.length; rowCount++) {
    if (rowCount % maxRows === 0) pages.push(offset);
    offset = record(offset);
    if (offset < 0) return null;
  }
  return (row = 0, column = 0): WorkbookStructuredPreview => {
    const startRow = Math.floor(row / maxRows) * maxRows;
    const startColumn = Math.floor(column / maxColumns) * maxColumns;
    const cells: WorkbookPreviewCell[] = [];
    let offset = pages[startRow / maxRows] ?? source.length;
    for (let r = 0; r < maxRows && offset < source.length; r++) {
      offset = record(offset, (col, value) => cells.push({ row:r, column:col, dataType:'text', value }), startColumn);
    }
    const truncated = rowCount > maxRows || columnCount > maxColumns;
    return {
      type:'workbook', truncated, limits:{maxRows, maxColumns, maxSheets:1},
      sheets:[{
        name, index:0, loaded:true, originRow:0, originColumn:0, startRow, startColumn, rowCount, columnCount,
        previewRowCount:Math.max(0, Math.min(maxRows, rowCount-startRow)),
        previewColumnCount:Math.max(0, Math.min(maxColumns, columnCount-startColumn)),
        mergedRanges:[], cells, truncated,
      }],
    };
  };
}
