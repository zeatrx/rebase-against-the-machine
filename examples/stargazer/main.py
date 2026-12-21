"""Explore the planets in our solar system."""

from pathlib import Path

from orbit.catalog import load_planets
from orbit.models import Planet


CATALOG = Path(__file__).parent / "data" / "planets.csv"


def describe(planet: Planet) -> str:
    """Format one row of the orbital report."""
    days = planet.orbital_period()
    return f"{planet.name:<10}  {planet.radius:6.2f} AU  {days:10,.1f} days"


def main() -> None:
    planets = load_planets(CATALOG)
    print(f"Solar system  /  {len(planets)} planets\n")

    # Show the inner planets first.
    for planet in sorted(planets, key=lambda p: p.radius):
        print(describe(planet))


if __name__ == "__main__":
    main()
