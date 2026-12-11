import { parseJobDescription } from "@/features/job/jobDescription";
import { t } from "@/lib/i18n";

export function JobDescription({ description }: { description: string }) {
  const blocks = parseJobDescription(description);
  return (
    <div className="description" data-testid="job-description">
      {blocks.map((block, index) => {
        if (block.kind === "heading") return <h4 key={index}>{block.text}</h4>;
        if (block.kind === "list") {
          return (
            <ul key={index}>
              {block.items.map((item, itemIndex) => (
                <li key={`${item}-${itemIndex}`}>{item}</li>
              ))}
            </ul>
          );
        }
        if (block.kind === "note") {
          return (
            <aside className="callout my-2" key={index}>
              <span>
                <strong>{t("note")}: </strong>
                {block.text}
              </span>
            </aside>
          );
        }
        return <p key={index}>{block.text}</p>;
      })}
    </div>
  );
}
