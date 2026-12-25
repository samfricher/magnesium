import { change, useShell } from "../state";

export function PageNotes({ className }: { className: string }) {
  const { notes } = useShell();
  if (notes.length === 0) return null;
  return (
    <div className={`${className} notices`}>
      {notes.map((text) => (
        <p key={text} className="record note">
          {text}{" "}
          <button className="plain" onClick={() => change({ notes: notes.filter((each) => each !== text) })}>
            Dismiss
          </button>
        </p>
      ))}
    </div>
  );
}
