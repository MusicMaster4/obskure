import { Button, Resolve } from "@obskure/ui";

export function Welcome({ onCreate, onRecover }: { onCreate: () => void; onRecover: () => void }) {
  return (
    <div className="welcome">
      <Resolve as="h1" className="welcome-word" text="obskure" delay={260} step={110} />
      <p className="lede welcome-lede">Passwords that stay on this computer.</p>
      <div className="actions">
        <Button variant="primary" onClick={onCreate}>
          Create vault
        </Button>
        <Button variant="quiet" onClick={onRecover}>
          I have a vault
        </Button>
      </div>
    </div>
  );
}
