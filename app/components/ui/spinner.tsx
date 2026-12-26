import { cn } from "@/lib/utils";

type SpinnerProps = {
  className?: string;
};

function Spinner({ className }: SpinnerProps) {
  return (
    <div
      data-slot="spinner"
      role="status"
      aria-label="Loading"
      className={cn(
        "size-6 animate-spin rounded-full border-2 border-muted border-t-primary",
        className,
      )}
    />
  );
}

export { Spinner };
