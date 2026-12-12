import { ArrowDown, ArrowUp, ChevronsUpDown } from "lucide-react";
import { useMemo, useState, type ReactNode } from "react";
import { getLocaleTag } from "@/lib/i18n";

export interface Column<T> {
  label: string;
  value(row: T): string | number | null;
  render?(row: T): ReactNode;
  numeric?: boolean;
}

/** Sort the actual values rather than their rounded or localized labels. */
export function DataTable<T>({
  rows,
  columns,
  rowKey,
  label,
}: {
  rows: readonly T[];
  columns: Column<T>[];
  rowKey(row: T): string;
  label: string;
}) {
  const [sort, setSort] = useState<{ index: number; descending: boolean } | null>(null);
  const column = sort && columns[sort.index];
  const ordered = useMemo(() => {
    if (!column || !sort) return rows;
    const collator = new Intl.Collator(getLocaleTag(), { numeric: true, sensitivity: "base" });
    return [...rows].sort((a, b) => {
      const left = column.value(a),
        right = column.value(b);
      if (left === null || right === null) return Number(left === null) - Number(right === null);
      const result =
        typeof left === "number" && typeof right === "number"
          ? left - right
          : collator.compare(String(left), String(right));
      return sort.descending ? -result : result;
    });
  }, [rows, column, sort]);

  return (
    <table className="table data-table" aria-label={label}>
      <thead>
        <tr>
          {columns.map(({ label, numeric }, index) => {
            const active = sort?.index === index;
            const Icon = !active ? ChevronsUpDown : sort.descending ? ArrowDown : ArrowUp;
            return (
              <th
                scope="col"
                key={index}
                className={numeric ? "num" : undefined}
                aria-sort={active ? (sort.descending ? "descending" : "ascending") : "none"}
              >
                <button
                  type="button"
                  onClick={() =>
                    setSort(
                      active && sort.descending === !numeric
                        ? null
                        : {
                            index,
                            descending: active ? !sort.descending : Boolean(numeric),
                          },
                    )
                  }
                >
                  {label} <Icon size={13} aria-hidden />
                </button>
              </th>
            );
          })}
        </tr>
      </thead>
      <tbody>
        {ordered.map((row) => (
          <tr key={rowKey(row)}>
            {columns.map((col, i) => (
              <td key={i} className={col.numeric ? "num" : undefined}>
                {col.render ? col.render(row) : (col.value(row) ?? "—")}
              </td>
            ))}
          </tr>
        ))}
      </tbody>
    </table>
  );
}
