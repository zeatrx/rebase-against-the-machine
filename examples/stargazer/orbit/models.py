from dataclasses import dataclass


@dataclass(frozen=True)
class Planet:
    name: str
    radius: float  # Semi-major axis in astronomical units

    def orbital_period(self) -> float:
        """Approximate the orbital period using Kepler's third law."""
        return 365.25 * self.radius**1.5
