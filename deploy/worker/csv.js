// RFC-4180 CSV parser and surgical row updater.
// Untouched rows are preserved byte-for-byte so GitHub PR diffs stay minimal
// and compatible with `fieldbook fmt --check`.

export function formatCsvField(value) {
  const str = value == null ? "" : String(value);
  if (str.includes(",") || str.includes('"') || str.includes("\n") || str.includes("\r")) {
    return '"' + str.replace(/"/g, '""') + '"';
  }
  return str;
}

export function formatCsvRow(fields) {
  return fields.map(formatCsvField).join(",");
}

// Split a CSV document into logical record spans while preserving raw slices.
export function splitCsvRecords(text) {
  const records = [];
  let i = 0;
  const len = text.length;
  // Strip UTF-8 BOM if present, remembering it for round-trip.
  const hasBom = len > 0 && text.charCodeAt(0) === 0xfeff;
  if (hasBom) i = 1;

  while (i < len) {
    const start = i;
    const fields = [];
    let field = "";
    let inQuotes = false;

    while (i < len) {
      const ch = text[i];
      if (inQuotes) {
        if (ch === '"') {
          if (i + 1 < len && text[i + 1] === '"') {
            field += '"';
            i += 2;
          } else {
            inQuotes = false;
            i += 1;
          }
        } else {
          field += ch;
          i += 1;
        }
      } else if (ch === '"' && field.length === 0) {
        inQuotes = true;
        i += 1;
      } else if (ch === ",") {
        fields.push(field);
        field = "";
        i += 1;
      } else if (ch === "\r" && i + 1 < len && text[i + 1] === "\n") {
        fields.push(field);
        records.push({ fields, raw: text.slice(start, i), eol: "\r\n" });
        i += 2;
        field = null;
        break;
      } else if (ch === "\n") {
        fields.push(field);
        records.push({ fields, raw: text.slice(start, i), eol: "\n" });
        i += 1;
        field = null;
        break;
      } else {
        field += ch;
        i += 1;
      }
    }

    if (field !== null) {
      fields.push(field);
      records.push({ fields, raw: text.slice(start, len), eol: "" });
    }
  }

  return { hasBom, records };
}

export function parseCsv(text) {
  const { hasBom, records } = splitCsvRecords(text);
  if (records.length === 0) {
    return { hasBom, headers: [], rows: [] };
  }
  const headers = records[0].fields;
  const rows = records.slice(1).map((rec) => {
    const obj = {};
    for (let c = 0; c < headers.length; c += 1) {
      obj[headers[c]] = rec.fields[c] ?? "";
    }
    return obj;
  });
  return { hasBom, headers, rows };
}

// Surgically update rows matched by `keyCol` -> Map(keyValue, patchObject).
// Returns { text, updatedKeys, missingKeys }.
export function updateCsvRows(text, keyCol, updatesByKey) {
  const { hasBom, records } = splitCsvRecords(text);
  if (records.length === 0) {
    throw new Error("CSV file is empty");
  }
  const headers = records[0].fields;
  const keyIdx = headers.indexOf(keyCol);
  if (keyIdx === -1) {
    throw new Error(`Missing key column: ${keyCol}`);
  }

  const colIndex = new Map();
  headers.forEach((h, idx) => colIndex.set(h, idx));

  const updatedKeys = [];
  const remaining = new Set(updatesByKey.keys());
  const out = [];
  if (hasBom) out.push("\ufeff");
  out.push(records[0].raw + records[0].eol);

  for (let r = 1; r < records.length; r += 1) {
    const rec = records[r];
    const key = rec.fields[keyIdx];
    if (updatesByKey.has(key)) {
      const patch = updatesByKey.get(key);
      const nextFields = rec.fields.slice();
      while (nextFields.length < headers.length) nextFields.push("");
      for (const [col, val] of Object.entries(patch)) {
        const idx = colIndex.get(col);
        if (idx === undefined) {
          throw new Error(`Unknown column: ${col}`);
        }
        nextFields[idx] = val == null ? "" : String(val);
      }
      out.push(formatCsvRow(nextFields) + rec.eol);
      updatedKeys.push(key);
      remaining.delete(key);
    } else {
      out.push(rec.raw + rec.eol);
    }
  }

  return {
    text: out.join(""),
    updatedKeys,
    missingKeys: Array.from(remaining),
  };
}

export function rowsToCsv(headers, rows) {
  const lines = [formatCsvRow(headers)];
  for (const row of rows) {
    lines.push(formatCsvRow(headers.map((h) => row[h] ?? "")));
  }
  return lines.join("\n") + "\n";
}
