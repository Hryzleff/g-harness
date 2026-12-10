import {
  flexRender,
  getCoreRowModel,
  getFilteredRowModel,
  getSortedRowModel,
  useReactTable,
  type ColumnDef,
  type SortingState,
} from "@tanstack/react-table";
import { ArrowDown, ArrowUp, ArrowUpDown, Download, Search } from "lucide-react";
import { useMemo, useState } from "react";
import { formatPlural, useLocale, useT } from "@/lib/i18n";
import { cn, formatNumber } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";

export type DataGridProps = {
  columns: string[];
  rows: unknown[][];
  className?: string;
  onExport?: () => void;
  exportLabel?: string;
  maxHeight?: number;
  compact?: boolean;
};

function isIdentifier(value: unknown): boolean {
  return typeof value === "string" && /^[A-Z]{2,}[-_]\d[\w-]*$/i.test(value);
}

function Cell({ value, compact }: { value: unknown; compact?: boolean }) {
  const locale = useLocale();
  if (value === null || value === undefined || value === "") {
    return <span className="text-muted-foreground/50">—</span>;
  }
  if (typeof value === "number") {
    return <span className="tabular-nums">{formatNumber(value, locale)}</span>;
  }
  if (typeof value === "boolean") {
    return <span className="font-mono text-[0.8125rem]">{value ? "true" : "false"}</span>;
  }
  const text = String(value);
  return (
    <span
      title={text}
      className={cn(
        "block truncate",
        isIdentifier(value) && "font-mono text-[0.8125rem] text-foreground/85",
        compact && "max-w-[220px]",
      )}
    >
      {text}
    </span>
  );
}

export function DataGrid({
  columns,
  rows,
  className,
  onExport,
  exportLabel = "CSV",
  maxHeight = 320,
  compact = false,
}: DataGridProps) {
  const { t, locale } = useT();
  const [sorting, setSorting] = useState<SortingState>([]);
  const [globalFilter, setGlobalFilter] = useState("");

  const tableColumns = useMemo<ColumnDef<unknown[], unknown>[]>(
    () =>
      columns.map((column, index) => ({
        id: `${index}:${column}`,
        accessorFn: (row) => row[index],
        header: column,
        cell: (info) => <Cell value={info.getValue()} compact={compact} />,
        sortingFn: "alphanumeric",
      })),
    [columns, compact],
  );

  const table = useReactTable({
    data: rows,
    columns: tableColumns,
    state: { sorting, globalFilter },
    onSortingChange: setSorting,
    onGlobalFilterChange: setGlobalFilter,
    getCoreRowModel: getCoreRowModel(),
    getSortedRowModel: getSortedRowModel(),
    getFilteredRowModel: getFilteredRowModel(),
  });

  const visibleRows = table.getRowModel().rows.length;
  const rowsLabel = formatPlural(
    visibleRows,
    {
      en: [t("grid.row.one"), t("grid.row.many")],
      ru: [t("grid.row.one"), t("grid.row.few"), t("grid.row.many")],
    },
    locale,
  );
  const columnsLabel = formatPlural(
    columns.length,
    {
      en: [t("grid.column.one"), t("grid.column.many")],
      ru: [t("grid.column.one"), t("grid.column.few"), t("grid.column.many")],
    },
    locale,
  );

  return (
    <div className={cn("overflow-hidden rounded-lg border border-border bg-card/40", className)}>
      <div className="flex items-center justify-between gap-2 border-b border-border bg-muted/25 px-2.5 py-1.5">
        <div className="flex items-center gap-2 text-[0.8125rem] text-muted-foreground">
          <span className="font-mono uppercase tracking-[0.08em]">
            {visibleRows} {rowsLabel}
          </span>
          <span className="text-border">/</span>
          <span className="font-mono">
            {columns.length} {columnsLabel}
          </span>
        </div>
        <div className="flex items-center gap-1.5">
          <div className="relative">
            <Search className="pointer-events-none absolute left-2 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground/70" />
            <Input
              value={globalFilter}
              onChange={(event) => setGlobalFilter(event.target.value)}
              placeholder={t("grid.filterPlaceholder")}
              className="h-6 w-[128px] rounded border-transparent bg-transparent pl-6 text-[0.8125rem] focus-visible:bg-background"
            />
          </div>
          {onExport ? (
            <Button
              variant="ghost"
              size="sm"
              className="h-6 gap-1 px-1.5 text-[0.8125rem] text-muted-foreground"
              onClick={onExport}
            >
              <Download className="size-3.5" />
              {exportLabel}
            </Button>
          ) : null}
        </div>
      </div>

      <div className="overflow-auto" style={{ maxHeight }}>
        <table className="w-full border-collapse text-left text-[0.8125rem]">
          <thead className="sticky top-0 z-10 bg-card">
            {table.getHeaderGroups().map((headerGroup) => (
              <tr key={headerGroup.id}>
                {headerGroup.headers.map((header) => {
                  const sorted = header.column.getIsSorted();
                  return (
                    <th
                      key={header.id}
                      className="whitespace-nowrap border-b border-border px-2.5 py-1.5 font-medium"
                    >
                      <button
                        type="button"
                        onClick={header.column.getToggleSortingHandler()}
                        className="group inline-flex items-center gap-1 font-mono text-[0.8125rem] uppercase tracking-[0.07em] text-muted-foreground transition-colors hover:text-foreground"
                      >
                        {flexRender(header.column.columnDef.header, header.getContext())}
                        {sorted === "asc" ? (
                          <ArrowUp className="size-3.5 text-foreground/70" />
                        ) : sorted === "desc" ? (
                          <ArrowDown className="size-3.5 text-foreground/70" />
                        ) : (
                          <ArrowUpDown className="size-3.5 opacity-0 transition-opacity group-hover:opacity-50" />
                        )}
                      </button>
                    </th>
                  );
                })}
              </tr>
            ))}
          </thead>
          <tbody>
            {table.getRowModel().rows.map((row) => (
              <tr key={row.id} className="group transition-colors hover:bg-muted/30">
                {row.getVisibleCells().map((cell) => (
                  <td
                    key={cell.id}
                    className="max-w-[340px] border-b border-border/60 px-2.5 py-1.5 align-top last:border-r-0"
                  >
                    {flexRender(cell.column.columnDef.cell, cell.getContext())}
                  </td>
                ))}
              </tr>
            ))}
            {visibleRows === 0 ? (
              <tr>
                <td
                  colSpan={columns.length}
                  className="px-3 py-6 text-center text-[0.8125rem] text-muted-foreground"
                >
                  {t("grid.noMatchingRows")}
                </td>
              </tr>
            ) : null}
          </tbody>
        </table>
      </div>
    </div>
  );
}
