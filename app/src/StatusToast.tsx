import { t } from "./language";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { AlertCircle, AlertTriangle, CheckCircle2, X } from "lucide-react";

type Tone = "success" | "warning" | "error";
type Props = {
  message: string;
  tone: Tone;
  hold?: boolean;
  children?: ReactNode;
  onDismiss?: () => void;
};

const presentation = {
  success: { label: "Erfolg", Icon: CheckCircle2, duration: 6000 },
  warning: { label: "Hinweis", Icon: AlertTriangle, duration: 10000 },
  error: { label: "Fehler", Icon: AlertCircle, duration: 12000 },
};

export function StatusToast({ message, tone, hold, children, onDismiss }: Props) {
  const [phase, setPhase] = useState<"visible" | "closing" | "hidden">("visible");
  const [hovered, setHovered] = useState(false);
  const [focused, setFocused] = useState(false);
  const { label, Icon, duration } = presentation[tone];
  const dismiss = useRef(onDismiss);

  useEffect(() => { dismiss.current = onDismiss; }, [onDismiss]);

  useEffect(() => {
    if (phase !== "visible" || hold || hovered || focused) return;
    const timer = window.setTimeout(() => setPhase("closing"), duration);
    return () => window.clearTimeout(timer);
  }, [phase, hold, hovered, focused, duration]);

  useEffect(() => {
    if (phase !== "closing") return;
    const timer = window.setTimeout(() => {
      setPhase("hidden");
      dismiss.current?.();
    }, 180);
    return () => window.clearTimeout(timer);
  }, [phase]);

  if (phase === "hidden") return null;
  return (
    <div
      className={"status-toast status-toast-" + tone + (phase === "closing" ? " is-closing" : "")}
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
      onFocus={() => setFocused(true)}
      onBlur={() => setFocused(false)}
    >
      <Icon size={18} aria-hidden="true" />
      <div className="status-toast-message" role={tone === "error" ? "alert" : "status"}>
        <span className="status-toast-label">{t(label)}</span>
        <span>{message}</span>
        {children}
      </div>
      <button
        type="button"
        className="status-toast-dismiss"
        aria-label={t("{0} schließen", [t(label)])}
        onClick={() => setPhase("closing")}
      >
        <X size={16} aria-hidden="true" />
      </button>
    </div>
  );
}
