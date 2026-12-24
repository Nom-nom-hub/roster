import { useEffect } from 'react';
import { Header, Hero, TeamSection } from './sections/Top';
import { Features } from './sections/Features';
import { BoardSection, HandbookSection, HireSection, OrgSection } from './sections/Company';
import { DryRunSection, EmailSection, PayrollSection } from './sections/Operations';
import { CatalogSection } from './sections/Catalog';
import { CtaSection, DaySection, Footer, TrustSection } from './sections/Close';

export default function App() {
  useEffect(() => {
    const elements = Array.from(document.querySelectorAll<HTMLElement>('.reveal'));
    const reduced = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    // Arms the CSS motion timelines. Under reduced motion this class is never
    // added, so every element stays in its plain, readable end state.
    document.documentElement.classList.toggle('m-on', !reduced);

    if (reduced || !('IntersectionObserver' in window)) {
      elements.forEach((element) => element.classList.add('is-visible'));
      return;
    }

    const observer = new IntersectionObserver(
      (entries) => {
        entries.forEach((entry) => {
          if (entry.isIntersecting) {
            entry.target.classList.add('is-visible');
            observer.unobserve(entry.target);
          }
        });
      },
      { threshold: 0.08, rootMargin: '0px 0px -40px 0px' },
    );

    elements.forEach((element) => observer.observe(element));
    return () => {
      observer.disconnect();
      document.documentElement.classList.remove('m-on');
    };
  }, []);

  return (
    <>
      <a className="skip-link" href="#main">
        Skip to content
      </a>
      <Header />
      <main id="main">
        <Hero />
        <TeamSection />
        <Features />
        <OrgSection />
        <BoardSection />
        <HireSection />
        <HandbookSection />
        <PayrollSection />
        <DryRunSection />
        <EmailSection />
        <CatalogSection />
        <TrustSection />
        <DaySection />
        <CtaSection />
      </main>
      <Footer />
    </>
  );
}
