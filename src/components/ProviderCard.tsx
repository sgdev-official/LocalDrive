import type { ComponentType, ReactNode } from "react";
import type { LucideProps } from "lucide-react";

interface ProviderCardProps {
  icon: ComponentType<LucideProps>;
  tone: "blue" | "amber" | "slate";
  name: string;
  description: string;
  badge?: string;
  disabled?: boolean;
  onClick?: () => void;
}

export function ProviderCard({
  icon: Icon,
  tone,
  name,
  description,
  badge,
  disabled,
  onClick,
}: ProviderCardProps) {
  const content: ReactNode = (
    <>
      <span className={`provider-icon tone-${tone}`}>
        <Icon size={22} strokeWidth={1.8} />
      </span>
      <span className="provider-copy">
        <span className="provider-name">
          {name}
          {badge && <span className="provider-badge">{badge}</span>}
        </span>
        <span className="provider-desc">{description}</span>
      </span>
      {!disabled && <span className="provider-plus">+</span>}
    </>
  );

  if (disabled) {
    return <div className="provider-card is-disabled">{content}</div>;
  }

  return (
    <button type="button" className="provider-card" onClick={onClick}>
      {content}
    </button>
  );
}
