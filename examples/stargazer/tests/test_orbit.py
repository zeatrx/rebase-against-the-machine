import unittest

from orbit.models import Planet


class OrbitTests(unittest.TestCase):
    def test_earth_year(self):
        self.assertAlmostEqual(Planet("Earth", 1).orbital_period(), 365.25)

    def test_distant_planet(self):
        self.assertAlmostEqual(Planet("Far", 4).orbital_period(), 8 * 365.25)
