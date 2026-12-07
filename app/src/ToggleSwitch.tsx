export function ToggleSwitch({ label, checked, disabled, radioGroup, onChange }: {
  label: string;
  checked: boolean;
  disabled?: boolean;
  radioGroup?: string;
  onChange: (checked: boolean) => void;
}) {
  return <label className="toggle-switch">
    <span className="toggle-switch-control">
      <input type={radioGroup ? "radio" : "checkbox"} name={radioGroup} role={radioGroup ? undefined : "switch"}
        checked={checked} disabled={disabled}
        onChange={event => onChange(event.currentTarget.checked)} />
      <span className="toggle-switch-track" aria-hidden="true" />
    </span>
    <span>{label}</span>
  </label>;
}
