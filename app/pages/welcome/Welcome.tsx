import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { Spinner } from "@/components/ui/spinner";
import { commands as db } from "@/lib/api/db";
import type { DbStatus } from "@/lib/api/db";
import { dbFileName } from "@/lib/constants/app";

/**
 * Default welcome page. It proves the stack end to end: i18n, the generated
 * constants (dbFileName), and a generated command binding round-tripping to the
 * Rust backend (getDbStatus). Replace it with your app's own pages.
 */
function Welcome() {
  const { t } = useTranslation("welcome");
  const [status, setStatus] = useState<DbStatus | null>(null);
  const [failed, setFailed] = useState(false);

  const refresh = useCallback(() => {
    db.getDbStatus()
      .then((s) => {
        setStatus(s);
        setFailed(false);
      })
      .catch(() => setFailed(true));
  }, []);

  useEffect(() => {
    refresh();
  }, [refresh]);

  return (
    <div className="flex min-h-screen items-center justify-center bg-background p-6 text-foreground">
      <Card className="w-full max-w-md">
        <CardHeader>
          <CardTitle>{t("title")}</CardTitle>
          <CardDescription>{t("description")}</CardDescription>
        </CardHeader>
        <CardContent className="flex flex-col gap-4">
          <p className="text-sm text-muted-foreground">
            {t("dbFile", { name: dbFileName })}
          </p>
          <div className="flex items-center gap-2 text-sm text-muted-foreground">
            {status === null && !failed ? <Spinner className="size-4" /> : null}
            <span>
              {failed
                ? t("backendError")
                : status
                  ? t("backendOk", {
                      open: String(status.open),
                      encrypted: String(status.encrypted),
                    })
                  : t("backendPending")}
            </span>
          </div>
          <Button onClick={refresh}>{t("refresh")}</Button>
          <div className="flex flex-col gap-2 border-t border-border pt-4">
            <p className="text-xs font-medium tracking-wide text-muted-foreground uppercase">
              {t("theme")}
            </p>
            <div className="flex flex-wrap gap-2">
              <Button size="sm">{t("primary")}</Button>
              <Button size="sm" variant="secondary">
                {t("secondary")}
              </Button>
              <Button size="sm" variant="outline">
                {t("outline")}
              </Button>
              <Button size="sm" variant="destructive">
                {t("destructive")}
              </Button>
            </div>
            <div className="flex gap-4 text-xs text-muted-foreground">
              <span className="flex items-center gap-1.5">
                <span className="size-3 rounded-full bg-success" />
                {t("success")}
              </span>
              <span className="flex items-center gap-1.5">
                <span className="size-3 rounded-full bg-warning" />
                {t("warning")}
              </span>
              <span className="flex items-center gap-1.5">
                <span className="size-3 rounded-full bg-danger" />
                {t("danger")}
              </span>
            </div>
          </div>
        </CardContent>
      </Card>
    </div>
  );
}

export default Welcome;
