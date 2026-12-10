import { Moon, Sun } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Tooltip } from "@/components/ui/tooltip";
import { useT } from "@/lib/i18n";
import { useApp } from "@/lib/store";

export function ThemeToggle() {
  const { t } = useT();
  const theme = useApp((state) => state.theme);
  const toggleTheme = useApp((state) => state.toggleTheme);
  return (
    <Tooltip content={theme === "dark" ? t("theme.light") : t("theme.dark")}>
      <Button variant="ghost" size="icon-sm" onClick={toggleTheme} aria-label={t("theme.toggleAria")}>
        {theme === "dark" ? <Sun className="size-4" /> : <Moon className="size-4" />}
      </Button>
    </Tooltip>
  );
}
