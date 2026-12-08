import { Check, ChevronsUpDown, Cpu } from "lucide-react";
import { Badge } from "@/components/reui/badge";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuLabel,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { useApp } from "@/lib/store";
import { protocolMeta, protocolShort } from "@/lib/protocols";
import { cn } from "@/lib/utils";

export function ModelSwitcher() {
  const connections = useApp((state) => state.modelConnections);
  const sessions = useApp((state) => state.sessions);
  const activeSessionId = useApp((state) => state.activeSessionId);
  const activeConnectionId = useApp((state) => state.activeConnectionId);
  const activeModelId = useApp((state) => state.activeModelId);
  const setModel = useApp((state) => state.setModel);

  const session = sessions.find((item) => item.id === activeSessionId);
  const current =
    connections.find(
      (item) => item.id === (session?.connectionId ?? activeConnectionId),
    ) ?? connections[0];
  const currentModelId =
    session?.modelId ??
    activeModelId ??
    current?.defaultModelId ??
    current?.models[0] ??
    "";

  if (!current) {
    return (
      <div className="rounded-lg border border-dashed border-sidebar-border px-2.5 py-2 text-[0.8125rem] text-muted-foreground/70">
        Подключения моделей не настроены.
      </div>
    );
  }

  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <button
          type="button"
          className="group w-full rounded-lg border border-sidebar-border bg-card/50 px-2.5 py-2 text-left transition-colors hover:border-border hover:bg-accent/50"
        >
          <div className="flex items-center justify-between">
            <span className="text-xs font-medium uppercase tracking-[0.12em] text-muted-foreground/80">
              Подключение
            </span>
            <span className="flex items-center gap-1 text-xs font-medium uppercase tracking-[0.08em] text-muted-foreground/60">
              <Cpu className="size-3.5" />
              {current.provider}
            </span>
          </div>
          <div className="mt-1.5 flex items-center justify-between gap-2">
            <span className="truncate text-sm font-medium text-foreground">{current.name}</span>
            <ChevronsUpDown className="size-3.5 shrink-0 text-muted-foreground/60 transition-colors group-hover:text-foreground" />
          </div>
          <div className="mt-0.5 truncate font-mono text-[0.8125rem] text-muted-foreground/75">
            {currentModelId}
          </div>
          <div className="mt-1 flex items-center gap-1">
            <span
              className={cn(
                "rounded border border-border/60 bg-background/30 px-1 py-0 font-mono text-xs",
                protocolMeta(current.protocol).tone,
              )}
            >
              {protocolShort(current.protocol)}
            </span>
            <span className="truncate font-mono text-[0.8125rem] text-muted-foreground/45">
              {current.baseUrl}
            </span>
          </div>
        </button>
      </DropdownMenuTrigger>

      <DropdownMenuContent side="right" align="start" sideOffset={8} className="w-[19.5rem]">
        <DropdownMenuLabel>Подключения моделей</DropdownMenuLabel>
        {connections.map((connection) => {
          const selected = connection.id === current.id;
          return (
            <DropdownMenuItem
              key={connection.id}
              onSelect={() =>
                void setModel(
                  connection.id,
                  connection.defaultModelId ?? connection.models[0] ?? "",
                )
              }
              className={cn("items-start py-2", selected && "bg-accent/60")}
            >
              <div className="mt-0.5 flex size-4 items-center justify-center">
                {selected ? <Check className="size-3.5 text-primary" /> : null}
              </div>
              <div className="min-w-0 flex-1">
                <div className="flex items-center gap-1.5">
                  <span className="text-sm font-medium text-foreground">{connection.name}</span>
                  <Badge variant="outline" size="xs" className={protocolMeta(connection.protocol).tone}>
                    {protocolShort(connection.protocol)}
                  </Badge>
                </div>
                <div className="mt-0.5 truncate font-mono text-[0.8125rem] text-muted-foreground">
                  {connection.defaultModelId ?? connection.models[0] ?? "—"}
                </div>
              </div>
            </DropdownMenuItem>
          );
        })}
        <DropdownMenuSeparator />
        <div className="px-2 py-1 text-[0.8125rem] leading-relaxed text-muted-foreground/70">
          Создание и редактирование — в «Настройках → Подключения моделей».
        </div>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
