export const keepKeys = (event: React.MouseEvent) => event.preventDefault();

export type MemoryControl = { on: boolean; practice: boolean; turn: (on: boolean) => void };

export function MemorySwitch({ on, practice, turn }: MemoryControl) {
  return (
    <span className="memory">
      <button
        type="button"
        role="switch"
        tabIndex={0}
        aria-checked={on}
        className={`memory-switch${on ? " on" : ""}`}
        data-drive="from-memory"
        title={on ? "The lesson’s links and the document beside it are closed" : undefined}
        onMouseDown={keepKeys}
        onClick={() => turn(!on)}
      >
        <span className="memory-track" aria-hidden="true" />
        From memory
      </button>
      {practice && (
        <span className="memory-note" data-role="memory-note">
          counts as practice
        </span>
      )}
    </span>
  );
}
