export function ToggleSwitch({ label, checked, disabled, onChange }: {
  label: string;
  checked: boolean;
  disabled?: boolean;
  onChange: (checked: boolean) => void;
}) {
  return <label className="toggle-switch">
    <span className="toggle-switch-control">
      <input type="checkbox" role="switch" checked={checked} disabled={disabled}
        onChange={event => onChange(event.currentTarget.checked)} />
      <span className="toggle-switch-track" aria-hidden="true" />
    </span>
    <span>{label}</span>
  </label>;
}
