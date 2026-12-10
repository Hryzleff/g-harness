import { useT } from "@/lib/i18n";
import { cn } from "@/lib/utils";

export type FilterOption = {
  value: string;
  label: string;
  count?: number;
};

export type FilterChipsProps = {
  options: FilterOption[];
  value: string | null;
  onChange: (value: string | null) => void;
  allLabel?: string;
  total?: number;
  className?: string;
};

export function FilterChips({
  options,
  value,
  onChange,
  allLabel,
  total,
  className,
}: FilterChipsProps) {
  const { t } = useT();
  const derivedTotal = options.reduce((sum, option) => sum + (option.count ?? 0), 0);
  const totalCount = total ?? derivedTotal;
  return (
    <div className={cn("flex flex-wrap items-center gap-1", className)}>
      <button
        type="button"
        onClick={() => onChange(null)}
        className={cn(
          "inline-flex h-8 items-center gap-1.5 rounded-full border px-2.5 text-[0.8125rem] transition-colors",
          value === null
            ? "border-primary/30 bg-primary/10 text-primary"
            : "border-border bg-transparent text-muted-foreground hover:bg-accent hover:text-foreground",
        )}
      >
        {allLabel ?? t("filters.all")}
        {totalCount > 0 ? <span className="font-mono text-xs opacity-70">{totalCount}</span> : null}
      </button>
      {options.map((option) => {
        const active = value === option.value;
        return (
          <button
            key={option.value}
            type="button"
            onClick={() => onChange(active ? null : option.value)}
            className={cn(
              "inline-flex h-8 items-center gap-1.5 rounded-full border px-2.5 text-[0.8125rem] transition-colors",
              active
                ? "border-primary/30 bg-primary/10 text-primary"
                : "border-border bg-transparent text-muted-foreground hover:bg-accent hover:text-foreground",
            )}
          >
            {option.label}
            {option.count !== undefined ? (
              <span className="font-mono text-xs opacity-70">{option.count}</span>
            ) : null}
          </button>
        );
      })}
    </div>
  );
}
