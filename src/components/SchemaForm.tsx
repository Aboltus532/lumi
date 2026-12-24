interface Field {
  type?: string;
  title?: string;
  description?: string;
  default?: unknown;
  enum?: unknown[];
  enumNames?: string[];
  minimum?: number;
  maximum?: number;
  format?: string;
  writeOnly?: boolean;
  "x-astra-advanced"?: boolean;
}

/** Settings of a plugin, described by a flat JSON Schema. */
export default function SchemaForm({ schema, values, onChange }: { schema: unknown; values: Record<string, unknown>; onChange: (v: Record<string, unknown>) => void }) {
  const fields = Object.entries((schema as { properties?: Record<string, Field> })?.properties ?? {});
  const advanced = fields.filter(([, f]) => f["x-astra-advanced"]);

  const row = ([name, f]: [string, Field]) => {
    const id = `cfg-${name}`;
    const value = values[name] ?? f.default;
    const set = (v: unknown) => onChange({ ...values, [name]: v });
    if (f.type === "boolean") {
      return (
        <label key={name} className="check">
          <input type="checkbox" checked={value === true} onChange={(e) => set(e.target.checked)} />
          <span>
            {f.title ?? name}
            {f.description && <small>{f.description}</small>}
          </span>
        </label>
      );
    }
    let control;
    if (f.enum) {
      const index = f.enum.findIndex((o) => o === value);
      control = (
        <select id={id} value={index} onChange={(e) => set(f.enum![Number(e.target.value)])}>
          {index < 0 && <option value={-1}>Не выбрано</option>}
          {f.enum.map((o, i) => (
            <option key={i} value={i}>
              {f.enumNames?.[i] ?? String(o)}
            </option>
          ))}
        </select>
      );
    } else if (f.type === "integer" || f.type === "number") {
      control = (
        <input
          id={id}
          type="number"
          min={f.minimum}
          max={f.maximum}
          step={f.type === "integer" ? 1 : "any"}
          value={typeof value === "number" ? value : ""}
          onChange={(e) => set(e.target.value === "" ? undefined : Number(e.target.value))}
        />
      );
    } else if (f.type === "string" || !f.type) {
      const text = typeof value === "string" ? value : "";
      control =
        f.format === "textarea" ? (
          <textarea id={id} rows={4} value={text} onChange={(e) => set(e.target.value)} />
        ) : (
          <input id={id} type={f.writeOnly || f.format === "password" ? "password" : "text"} autoComplete="off" value={text} onChange={(e) => set(e.target.value)} />
        );
    } else {
      control = <p className="muted small">Это поле ({f.type}) в Lumi не редактируется.</p>;
    }
    return (
      <div key={name} className="field">
        <label htmlFor={id}>{f.title ?? name}</label>
        {control}
        {f.description && <small>{f.description}</small>}
      </div>
    );
  };

  if (fields.length === 0) return <p className="muted">У этого плагина нет настроек.</p>;
  return (
    <div className="form">
      {fields.filter(([, f]) => !f["x-astra-advanced"]).map(row)}
      {advanced.length > 0 && (
        <details>
          <summary>Дополнительно</summary>
          {advanced.map(row)}
        </details>
      )}
    </div>
  );
}
