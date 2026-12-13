import { useId, useLayoutEffect, useRef } from "react";
import { bytes } from "./model";
import { locationPath } from "./scan-model";

export type ManagedAction = "quarantine" | "restore" | "remove";

type SelectedFile = {
  original: string;
  vault: string;
  logicalBytes: number;
  allocatedBytes: number;
  producer: string;
};

const operation = {
  quarantine: { label: "Quarantine", warning: "Moves the files into the vault on the same volume. Their storage generally stays in use." },
  restore: { label: "Restore", warning: "Returns the files to their original locations. If a destination is occupied, its file stays in the vault." },
  remove: { label: "Permanently remove", warning: "This deletes the selected files from the vault. This action cannot be undone." },
} satisfies Record<ManagedAction, { label: string; warning: string }>;

export function ManagedConfirmation({ action, items, opener, disabled, cancel, confirm }: {
  action: ManagedAction;
  items: SelectedFile[];
  opener: HTMLButtonElement;
  disabled: boolean;
  cancel: () => void;
  confirm: () => void;
}) {
  const title = useId();
  const description = useId();
  const dialog = useRef<HTMLDialogElement>(null);
  const cancelButton = useRef<HTMLButtonElement>(null);
  const { label, warning } = operation[action];
  const logicalBytes = items.reduce((total, item) => total + item.logicalBytes, 0);
  const allocatedBytes = items.reduce((total, item) => total + item.allocatedBytes, 0);

  useLayoutEffect(() => {
    const node = dialog.current;
    node?.showModal();
    cancelButton.current?.focus();
    return () => {
      node?.close();
      opener.focus();
    };
  }, [opener]);

  return <dialog className="confirmationDialog managedConfirmation" ref={dialog} aria-labelledby={title}
    aria-describedby={description} onCancel={event => { event.preventDefault(); cancel(); }}>
    <h2 id={title}>{label} {items.length === 1 ? "this file?" : "these files?"}</h2>
    <p id={description}>{warning}</p>
    <strong className="managedConfirmationTotal">
      {`${items.length} ${items.length === 1 ? "item" : "items"} · ${bytes(logicalBytes)} logical · ${bytes(allocatedBytes)} allocated at enrollment`}
    </strong>
    <ul className="managedConfirmationItems" aria-label="Selected files" tabIndex={0}>
      {items.map(item => <li key={item.original}>
        <dl className="recoveryPaths">
          <div><dt>Original location</dt><dd>{locationPath(item.original)}</dd></div>
          <div><dt>Vault location</dt><dd>{locationPath(item.vault)}</dd></div>
          <div><dt>Size</dt><dd>{bytes(item.logicalBytes)} logical · {bytes(item.allocatedBytes)} allocated at enrollment</dd></div>
          {action === "quarantine" && <div><dt>Producer evidence</dt><dd>{item.producer}</dd></div>}
        </dl>
      </li>)}
    </ul>
    <div className="reviewActions">
      <button type="button" ref={cancelButton} onClick={cancel}>Cancel</button>
      <button type="button" className={action === "remove" ? "managedDestructive" : "primary"}
        disabled={disabled || !items.length} onClick={confirm}>{label}</button>
    </div>
  </dialog>;
}
