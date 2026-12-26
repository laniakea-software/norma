import * as React from "react";

import { cn } from "@/lib/utils";

function Input({
  className,
  type,
  disableAutocorrect = true,
  ...props
}: React.ComponentProps<"input"> & { disableAutocorrect?: boolean }) {
  return (
    <input
      type={type}
      data-slot="input"
      autoCorrect={disableAutocorrect ? "off" : undefined}
      autoCapitalize={disableAutocorrect ? "off" : undefined}
      spellCheck={disableAutocorrect ? false : undefined}
      className={cn(
        "h-9 w-full rounded-md border bg-background px-3 text-sm outline-none transition-colors placeholder:text-muted-foreground focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:cursor-not-allowed disabled:opacity-50 aria-invalid:border-destructive aria-invalid:ring-destructive/20 dark:aria-invalid:ring-destructive/40",
        className,
      )}
      {...props}
    />
  );
}

export { Input };
