import { CheckCircle2, FolderOpen, Globe, Lock, ShieldCheck, Wifi } from "lucide-react";
import { useEffect, useState } from "react";
import { toast } from "sonner";
import { Badge } from "@/components/reui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import * as api from "@/lib/api";
import { useT } from "@/lib/i18n";
import type { ProxyConfig, SecurityStatus } from "@/lib/types";

const EMPTY_PROXY: ProxyConfig = {
  httpProxy: "",
  httpsProxy: "",
  noProxy: "",
  caBundlePath: "",
};

export function SettingsSecuritySection() {
  const { t } = useT();
  const [status, setStatus] = useState<SecurityStatus | null>(null);
  const [proxy, setProxy] = useState<ProxyConfig>(EMPTY_PROXY);
  const [saving, setSaving] = useState(false);
  const [testUrl, setTestUrl] = useState("https://api.openai.com");
  const [testing, setTesting] = useState(false);
  const [testResult, setTestResult] = useState<{ ok: boolean; text: string } | null>(null);

  useEffect(() => {
    void api.getSecurityStatus().then(setStatus).catch(() => setStatus(null));
    void api.getProxyConfig().then(setProxy).catch(() => setProxy(EMPTY_PROXY));
  }, []);

  const handleSave = async () => {
    setSaving(true);
    try {
      const saved = await api.setProxyConfig(proxy);
      setProxy(saved);
      toast.success(t("settings.network.savedToast"));
    } catch (error) {
      toast.error(t("settings.network.saveError"), {
        description: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setSaving(false);
    }
  };

  const handleBrowseCa = async () => {
    const picked = await api.pickCaBundleFile();
    if (picked) {
      setProxy((prev) => ({ ...prev, caBundlePath: picked }));
    }
  };

  const handleTest = async () => {
    setTesting(true);
    setTestResult(null);
    try {
      const res = await api.testProxyConnection(testUrl);
      setTestResult({ ok: true, text: res });
      toast.success(t("settings.network.testOk"), { description: res });
    } catch (error) {
      const msg = error instanceof Error ? error.message : String(error);
      setTestResult({ ok: false, text: msg });
      toast.error(t("settings.network.testError"), { description: msg });
    } finally {
      setTesting(false);
    }
  };

  return (
    <div className="space-y-4">
      <div className="rounded-xl border border-border/70 bg-card/45 p-4">
        <div className="flex items-start justify-between gap-3">
          <div>
            <h2 className="text-sm font-semibold text-foreground">
              {t("settings.network.postureTitle")}
            </h2>
            <p className="mt-0.5 text-xs text-muted-foreground">
              {t("settings.network.postureDescription")}
            </p>
          </div>
          <ShieldCheck className="size-4 shrink-0 text-primary" />
        </div>

        <div className="mt-3 divide-y divide-border/60">
          <div className="flex items-center justify-between gap-3 py-2.5">
            <span className="flex items-center gap-2 text-sm text-foreground/90">
              <Lock className="size-3.5 text-muted-foreground" />
              {t("settings.network.encryptionLabel")}
            </span>
            <Badge variant="success" size="xs" className="font-mono">
              {status?.encryptionBackend ?? "…"} · ChaCha20-Poly1305
            </Badge>
          </div>
          <div className="flex items-center justify-between gap-3 py-2.5">
            <span className="flex items-center gap-2 text-sm text-foreground/90">
              <CheckCircle2 className="size-3.5 text-muted-foreground" />
              {t("settings.network.confinementLabel")}
            </span>
            <Badge variant="outline" size="xs" className="font-mono">
              {status?.osConfinement ?? "…"}
            </Badge>
          </div>
        </div>
      </div>

      <div className="rounded-xl border border-border/70 bg-card/45 p-4">
        <div className="flex items-start justify-between gap-3">
          <div>
            <h2 className="text-sm font-semibold text-foreground">
              {t("settings.network.proxyTitle")}
            </h2>
            <p className="mt-0.5 text-xs leading-relaxed text-muted-foreground">
              {t("settings.network.proxyDescription")}
            </p>
          </div>
          <Globe className="size-4 shrink-0 text-muted-foreground" />
        </div>

        <div className="mt-4 space-y-3">
          <div className="grid gap-3 sm:grid-cols-2">
            <label className="space-y-1">
              <span className="text-xs font-medium text-muted-foreground">
                {t("settings.network.httpProxy")}
              </span>
              <Input
                value={proxy.httpProxy}
                onChange={(e) => setProxy((p) => ({ ...p, httpProxy: e.target.value }))}
                placeholder="http://proxy.corp:8080"
              />
            </label>
            <label className="space-y-1">
              <span className="text-xs font-medium text-muted-foreground">
                {t("settings.network.httpsProxy")}
              </span>
              <Input
                value={proxy.httpsProxy}
                onChange={(e) => setProxy((p) => ({ ...p, httpsProxy: e.target.value }))}
                placeholder="http://proxy.corp:8443"
              />
            </label>
          </div>

          <label className="block space-y-1">
            <span className="text-xs font-medium text-muted-foreground">
              {t("settings.network.noProxy")}
            </span>
            <Input
              value={proxy.noProxy}
              onChange={(e) => setProxy((p) => ({ ...p, noProxy: e.target.value }))}
              placeholder=".corp.internal, 10.0.0.0/8"
            />
          </label>

          <div className="space-y-1">
            <span className="text-xs font-medium text-muted-foreground">
              {t("settings.network.caBundle")}
            </span>
            <div className="flex items-center gap-2">
              <Input
                value={proxy.caBundlePath}
                onChange={(e) => setProxy((p) => ({ ...p, caBundlePath: e.target.value }))}
                placeholder="C:\certs\corporate-ca.pem"
                className="flex-1 font-mono"
              />
              <Button type="button" variant="outline" size="sm" onClick={() => void handleBrowseCa()}>
                <FolderOpen className="size-3.5" />
                {t("settings.network.browse")}
              </Button>
            </div>
          </div>

          <div className="flex flex-wrap items-center justify-between gap-2 border-t border-border/50 pt-3">
            <Button type="button" size="sm" disabled={saving} onClick={() => void handleSave()}>
              {t("settings.network.save")}
            </Button>

            <div className="flex flex-1 items-center justify-end gap-2">
              <Input
                value={testUrl}
                onChange={(e) => setTestUrl(e.target.value)}
                placeholder={t("settings.network.testUrlPlaceholder")}
                className="max-w-[16rem] font-mono text-xs"
              />
              <Button
                type="button"
                variant="outline"
                size="sm"
                disabled={testing}
                onClick={() => void handleTest()}
              >
                <Wifi className="size-3.5" />
                {t("settings.network.testButton")}
              </Button>
            </div>
          </div>

          {testResult ? (
            <div
              className={`rounded-md border px-3 py-2 font-mono text-xs ${
                testResult.ok
                  ? "border-success/40 bg-success/10 text-success"
                  : "border-destructive/40 bg-destructive/10 text-destructive"
              }`}
            >
              {testResult.text}
            </div>
          ) : null}
        </div>
      </div>
    </div>
  );
}
