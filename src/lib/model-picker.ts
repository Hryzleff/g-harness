import {
  resolveModelRowIcon,
  resolveProviderIcon,
  type ProviderIconId,
} from "@/components/brand/provider-icons";
import { formatModelWindow, modelWindow, type ModelWindowSource } from "./model-metadata";
import type { ModelConnection, Session } from "./types";

/** What the composer considers "the current model": a connection plus a model id. */
export type ModelTarget = { connectionId: string; modelId: string };

export type ModelOption = {
  connectionId: string;
  connectionName: string;
  provider: string;
  providerIconId: ProviderIconId;
  /** Family mark when the id names one, otherwise the provider mark. */
  iconId: ProviderIconId;
  modelId: string;
  /** Real window only: `—` when neither an override nor the catalog knows it. */
  windowLabel: string;
  windowSource: ModelWindowSource;
  reasoning: boolean;
  vision: boolean;
  isDefault: boolean;
  isActive: boolean;
};

/**
 * Exactly one row may wear the check mark. Comparing only model ids made every
 * connection that lists the same id (two gateways serving `deepseek-v3`, or a
 * local and a cloud Ollama) render `✓` on all of them.
 */
export function isActiveModel(
  target: ModelTarget | null | undefined,
  active: ModelTarget | null | undefined,
): boolean {
  if (!target || !active) return false;
  return target.connectionId === active.connectionId && target.modelId === active.modelId;
}

/** `vendor/model` ids are stored verbatim; the composer button shows the name. */
export function shortModelName(modelId: string): string {
  const trimmed = modelId.trim();
  if (!trimmed) return "—";
  const slash = trimmed.lastIndexOf("/");
  return slash === -1 ? trimmed : trimmed.slice(slash + 1);
}

export function modelWindowLabel(connection: ModelConnection, modelId: string): string {
  return formatModelWindow(modelWindow(connection, modelId).tokens);
}

export function modelOption(
  connection: ModelConnection,
  modelId: string,
  active: ModelTarget | null,
): ModelOption {
  const metadata = connection.modelMetadata?.[modelId];
  const window = modelWindow(connection, modelId);
  return {
    connectionId: connection.id,
    connectionName: connection.name,
    provider: connection.provider,
    providerIconId: resolveProviderIcon(connection.provider, connection.name),
    iconId: resolveModelRowIcon(connection.provider, connection.name, modelId),
    modelId,
    windowLabel: formatModelWindow(window.tokens),
    windowSource: window.source,
    reasoning: metadata?.reasoning === true,
    vision: metadata?.vision === true,
    isDefault: connection.defaultModelId === modelId,
    isActive: isActiveModel({ connectionId: connection.id, modelId }, active),
  };
}

export type ModelGroup = {
  connectionId: string;
  connectionName: string;
  provider: string;
  iconId: ProviderIconId;
  models: ModelOption[];
};

/**
 * Flattens every connection into rows and groups them back per connection.
 * The query matches the model id and the connection name, so searching
 * "ollama" keeps the models of a connection the user named that way.
 */
export function modelGroups(
  connections: ModelConnection[],
  query: string,
  active: ModelTarget | null,
): ModelGroup[] {
  const needle = query.trim().toLowerCase();
  const groups: ModelGroup[] = [];
  for (const connection of connections) {
    const models = connection.models
      .filter(
        (modelId) =>
          !needle ||
          modelId.toLowerCase().includes(needle) ||
          connection.name.toLowerCase().includes(needle),
      )
      .map((modelId) => modelOption(connection, modelId, active));
    if (models.length === 0) continue;
    groups.push({
      connectionId: connection.id,
      connectionName: connection.name,
      provider: connection.provider,
      iconId: resolveProviderIcon(connection.provider, connection.name),
      models,
    });
  }
  return groups;
}

/** The last few distinct connection/model pairs the user actually ran. */
export function recentModelTargets(sessions: Session[], limit = 5): ModelTarget[] {
  const seen = new Set<string>();
  const targets: ModelTarget[] = [];
  for (const session of sessions) {
    if (!session.connectionId || !session.modelId) continue;
    const key = `${session.connectionId}::${session.modelId}`;
    if (seen.has(key)) continue;
    seen.add(key);
    targets.push({ connectionId: session.connectionId, modelId: session.modelId });
    if (targets.length >= limit) break;
  }
  return targets;
}

/**
 * Recent rows keep the provider name on every row because the list mixes
 * connections, and resolve to `null` when the model no longer exists.
 */
export function recentModelOptions(
  connections: ModelConnection[],
  sessions: Session[],
  active: ModelTarget | null,
  limit = 5,
): ModelOption[] {
  const options: ModelOption[] = [];
  for (const target of recentModelTargets(sessions, limit)) {
    const connection = connections.find((item) => item.id === target.connectionId);
    if (!connection?.models.includes(target.modelId)) continue;
    options.push(modelOption(connection, target.modelId, active));
  }
  return options;
}

/** Number of enabled skills plus enabled MCP servers of this chat. */
export function activeToolCount(mcpCount: number, skillCount: number): number {
  return Math.max(0, mcpCount) + Math.max(0, skillCount);
}
