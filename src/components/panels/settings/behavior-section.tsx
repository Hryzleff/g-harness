import { SettingsUsageAndAlertsCard } from "@/components/panels/settings-usage-card";
import { Card, SettingRow } from "@/components/panels/settings/shared";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { useT } from "@/lib/i18n";
import type { useApp } from "@/lib/store";

export function BehaviorSection({
  connections,
  defaultConnectionId,
  defaultModelId,
  btwModelId,
  fastModelSpec,
  oracleModelSpec,
  onModel,
  onBtwModel,
  onFastModel,
  onOracleModel,
  head,
  tail,
  onHead,
  onTail,
  onCancel,
  onSave,
}: {
  connections: ReturnType<typeof useApp.getState>["modelConnections"];
  defaultConnectionId: string;
  defaultModelId: string;
  btwModelId: string;
  fastModelSpec: string;
  oracleModelSpec: string;
  onModel: (connectionId: string, modelId: string) => void;
  onBtwModel: (id: string) => void;
  onFastModel: (spec: string) => void;
  onOracleModel: (spec: string) => void;
  head: number;
  tail: number;
  onHead: (value: number) => void;
  onTail: (value: number) => void;
  onCancel: () => void;
  onSave: () => void;
}) {
  const { t } = useT();
  return (
    <>
      <Card
        title={t("settings.behavior.models.title")}
        description={t("settings.behavior.models.description")}
      >
        <div className="divide-y divide-border/60">
          <SettingRow
            label={t("settings.behavior.defaultModel.label")}
            description={t("settings.behavior.defaultModel.description")}
            control={
              <select
                value={`${defaultConnectionId}::${defaultModelId}`}
                onChange={(event) => {
                  const [connectionId, modelId] = event.target.value.split("::");
                  onModel(connectionId, modelId ?? "");
                }}
                className="h-9 min-w-[16.25rem] rounded-md border border-border bg-transparent px-2 text-sm text-foreground outline-none focus:border-ring/60"
              >
                {connections.flatMap((connection) =>
                  connection.models.map((model) => (
                    <option
                      key={`${connection.id}::${model}`}
                      value={`${connection.id}::${model}`}
                      className="bg-popover"
                    >
                      {connection.name} · {model}
                    </option>
                  )),
                )}
              </select>
            }
          />
          <SettingRow
            label={t("settings.behavior.btwModel.label")}
            description={t("settings.behavior.btwModel.description")}
            control={
              <select
                value={btwModelId}
                onChange={(event) => onBtwModel(event.target.value)}
                className="h-9 min-w-[13.125rem] rounded-md border border-border bg-transparent px-2 text-sm text-foreground outline-none focus:border-ring/60"
              >
                <option value="" className="bg-popover">
                  {t("settings.behavior.btwModel.sameAsSession")}
                </option>
                {connections.map((connection) => (
                  <option key={connection.id} value={connection.id} className="bg-popover">
                    {connection.name}
                  </option>
                ))}
              </select>
            }
          />
          <SettingRow
            label={t("settings.behavior.fastModel.label")}
            description={t("settings.behavior.fastModel.description")}
            control={
              <select
                value={fastModelSpec}
                onChange={(event) => onFastModel(event.target.value)}
                className="h-9 min-w-[16.25rem] rounded-md border border-border bg-transparent px-2 text-sm text-foreground outline-none focus:border-ring/60"
              >
                <option value="" className="bg-popover">
                  {t("settings.behavior.btwModel.sameAsSession")}
                </option>
                {connections.flatMap((connection) =>
                  connection.models.map((model) => (
                    <option
                      key={`${connection.id}::${model}`}
                      value={`${connection.id}::${model}`}
                      className="bg-popover"
                    >
                      {connection.name} · {model}
                    </option>
                  )),
                )}
              </select>
            }
          />
          <SettingRow
            label={t("settings.behavior.oracleModel.label")}
            description={t("settings.behavior.oracleModel.description")}
            control={
              <select
                value={oracleModelSpec}
                onChange={(event) => onOracleModel(event.target.value)}
                className="h-9 min-w-[16.25rem] rounded-md border border-border bg-transparent px-2 text-sm text-foreground outline-none focus:border-ring/60"
              >
                <option value="" className="bg-popover">
                  {t("settings.behavior.btwModel.sameAsSession")}
                </option>
                {connections.flatMap((connection) =>
                  connection.models.map((model) => (
                    <option
                      key={`${connection.id}::${model}`}
                      value={`${connection.id}::${model}`}
                      className="bg-popover"
                    >
                      {connection.name} · {model}
                    </option>
                  )),
                )}
              </select>
            }
          />
        </div>
      </Card>

      <Card
        title={t("settings.behavior.truncation.title")}
        description={t("settings.behavior.truncation.description")}
      >
        <div className="divide-y divide-border/60">
          <SettingRow
            label={t("settings.behavior.truncation.headLabel")}
            description={t("settings.behavior.truncation.headDescription")}
            control={
              <Input
                type="number"
                min={1}
                max={500}
                value={head}
                onChange={(event) => onHead(Number(event.target.value) || 1)}
                className="h-9 w-[5.75rem] text-right font-mono text-[0.8125rem]"
              />
            }
          />
          <SettingRow
            label={t("settings.behavior.truncation.tailLabel")}
            description={t("settings.behavior.truncation.tailDescription")}
            control={
              <Input
                type="number"
                min={1}
                max={500}
                value={tail}
                onChange={(event) => onTail(Number(event.target.value) || 1)}
                className="h-9 w-[5.75rem] text-right font-mono text-[0.8125rem]"
              />
            }
          />
        </div>
        <div className="mt-3 flex items-center justify-end gap-1.5 border-t border-border/60 pt-3">
          <Button variant="ghost" size="sm" onClick={onCancel}>
            {t("settings.action.cancel")}
          </Button>
          <Button size="sm" onClick={onSave}>
            {t("settings.action.saveChanges")}
          </Button>
        </div>
      </Card>

      <SettingsUsageAndAlertsCard />
    </>
  );
}
