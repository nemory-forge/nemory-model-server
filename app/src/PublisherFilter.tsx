import { useId, useRef, useState } from "react";
import { t } from "./language";

const publishers = ["Qwen", "google", "mistralai", "meta-llama", "unsloth"];

export function PublisherFilter({ value, onChange }: { value: string; onChange: (value: string) => void }) {
  const input = useRef<HTMLInputElement>(null);
  const listId = useId();
  const [open, setOpen] = useState(false);
  const [filter, setFilter] = useState(false);
  const [active, setActive] = useState(-1);
  const options = filter ? publishers.filter(publisher => publisher.toLowerCase().includes(value.trim().toLowerCase())) : publishers;
  const expanded = open && options.length > 0;

  function close() {
    setOpen(false);
    setActive(-1);
  }

  function choose(publisher: string) {
    onChange(publisher);
    close();
  }

  return <div className="hub-publisher">
    <input ref={input} className="hub-author" role="combobox" aria-autocomplete="list"
      aria-expanded={expanded} aria-controls={expanded ? listId : undefined}
      aria-activedescendant={expanded && active >= 0 ? listId + "-" + active : undefined}
      aria-label={t("Herausgeber filtern")} placeholder={t("Alle Herausgeber")}
      title={t("Hugging-Face-Herausgeber, z. B. Qwen oder unsloth")} autoComplete="off"
      value={value}
      onBlur={close}
      onChange={event => {
        onChange(event.target.value);
        setFilter(true);
        setActive(-1);
        setOpen(true);
      }}
      onKeyDown={event => {
        if (event.key === "Escape" && expanded) {
          event.preventDefault();
          close();
        } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
          event.preventDefault();
          const down = event.key === "ArrowDown";
          if (!expanded) {
            setFilter(false);
            setOpen(true);
            setActive(down ? 0 : publishers.length - 1);
          } else {
            setActive(index => down ? Math.min(options.length - 1, index + 1) : Math.max(0, index - 1));
          }
        } else if (event.key === "Enter" && expanded && options[active]) {
          event.preventDefault();
          choose(options[active]);
        }
      }}/>
    <button type="button" className="hub-publisher-toggle" tabIndex={-1}
      aria-label={t("Herausgebervorschläge anzeigen")} aria-expanded={expanded}
      onMouseDown={event => event.preventDefault()}
      onClick={() => {
        input.current?.focus();
        if (expanded) close();
        else { setFilter(false); setActive(-1); setOpen(true); }
      }}/>
    {expanded && <ul className="hub-publisher-options" role="listbox" id={listId} aria-label={t("Herausgebervorschläge")}>
      {options.map((publisher, index) => <li role="option" id={listId + "-" + index} key={publisher}
        aria-selected={publisher === value} data-active={index === active || undefined}
        onMouseDown={event => event.preventDefault()} onClick={() => choose(publisher)}>
        {publisher}
      </li>)}
    </ul>}
  </div>;
}
